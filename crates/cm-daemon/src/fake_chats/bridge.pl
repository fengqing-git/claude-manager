#!/usr/bin/perl
# Plays a chat's bridge in the fake build: for tests/chat_runner.rs and tests/remote_chats.rs, and
# for conversations played from a folder (`CM_FAKE_CHATS`, see mod.rs). It keeps its pid (`pid`)
# and what it is sent in the folder it is given (the program line, `init`, then every command),
# says `ready` (`ready.json` when the test wrote one), answers `fill_prompt` and `image` as the
# bridge would (while `dialog` exists, that a dialog holds the terminal's keys), and prints
# whatever the test drops into `say/`, oldest name first. It ends when its input closes or `exit`
# appears, and kills itself, by its own pid, once `kill` appears (which it takes away first).
#
# Given a second folder, it also leaves Claude Code's record there as Claude Code would in its
# `~/.claude/projects`: each person's message it prints (`user` of an origin the engine takes for
# the person's, `cm_chat::conversation::PERSON_ORIGINS`, in the
# session the last `hello` or `turn_start` named) becomes a line of
# `<folder>/<project code of its working directory>/<session>.jsonl`, and then says its id
# (`user_ref`) as the plugin does once Claude Code wrote it. Nothing else is recorded: the record
# holds the person's messages only.
use strict;
use warnings;
use Cwd qw(getcwd);
use File::Path qw(make_path);
use IO::Handle;
use IO::Select;
use JSON::PP;
use POSIX qw(strftime);
use Time::HiRes qw(time);

my $dir = shift @ARGV or die "no folder\n";
my $records = shift @ARGV;
STDOUT->autoflush(1);
my $json = JSON::PP->new->canonical;
my $bytes = JSON::PP->new->utf8->canonical;
my $session;
my %parents;
my %is_person = map { $_ => 1 } qw(composer bridge plugin_user);

sub keep {
    my ($name, $text) = @_;
    open(my $out, '>>', "$dir/$name") or die "$name: $!\n";
    print $out $text;
    close $out;
}

sub slurp {
    my ($path) = @_;
    open(my $in, '<', $path) or return undef;
    local $/;
    my $text = <$in>;
    close $in;
    return $text;
}

sub say_line {
    my ($message) = @_;
    print $json->encode($message), "\n";
}

# Claude Code's project code: each UTF-16 unit that is not an ASCII letter or digit becomes `-`.
# One past 200 characters gets a hash too, which is not played: no record then.
sub project_key {
    my ($path) = @_;
    my $text = $path;
    utf8::decode($text);
    my $key = join '', map { /^[A-Za-z0-9]$/ ? $_ : (ord($_) > 0xFFFF ? '--' : '-') } split //, $text;
    return length($key) <= 200 ? $key : undef;
}

sub last_uuid {
    my ($path) = @_;
    my $text = slurp($path) // return undef;
    my @lines = grep { length } split /\n/, $text;
    return undef unless @lines;
    my $last = eval { decode_json($lines[-1]) } or return undef;
    return $last->{uuid};
}

sub record {
    my ($text) = @_;
    return unless defined $records && defined $session;
    return unless $session =~ /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
    my $cwd = getcwd() // return;
    my $key = project_key($cwd) // return;
    my $folder = "$records/$key";
    make_path($folder);
    my $now = time;
    my $uuid = sprintf('%08x-%04x-4%03x-%04x-%012x', int(rand(2**32)), int(rand(2**16)),
        int(rand(2**12)), 0x8000 | int(rand(2**14)), int(rand(2**48)));
    my $stamp = strftime('%Y-%m-%dT%H:%M:%S', gmtime($now)) . sprintf('.%03dZ', ($now - int($now)) * 1000);
    my $place = $cwd;
    utf8::decode($place);
    # A session taken up again goes on from the last record it holds, as `--resume` does.
    $parents{$session} //= last_uuid("$folder/$session.jsonl");
    my $line = $bytes->encode({type => 'user', uuid => $uuid, parentUuid => $parents{$session},
        cwd => $place, sessionId => $session, timestamp => $stamp, entrypoint => 'cli',
        message => {role => 'user', content => $text}});
    open(my $out, '>>', "$folder/$session.jsonl") or return;
    print $out "$line\n";
    close $out;
    $parents{$session} = $uuid;
    print $bytes->encode({type => 'event', event => {kind => 'user_ref', ref => $uuid, text => $text}}), "\n";
}

# What a line the bridge prints says that Claude Code would keep.
sub heard {
    my ($line) = @_;
    return unless defined $records;
    my $message = eval { decode_json($line) } or return;
    my $type = $message->{type} // '';
    if ($type eq 'hello') {
        $session = $message->{session} if defined $message->{session};
        return;
    }
    return unless $type eq 'event' && ref $message->{event} eq 'HASH';
    my $event = $message->{event};
    my $kind = $event->{kind} // '';
    if ($kind eq 'turn_start' && defined $event->{session}) {
        $session = $event->{session};
    } elsif ($kind eq 'user' && $is_person{$event->{origin} // ''} && defined $event->{text}) {
        record($event->{text});
    }
}

mkdir "$dir/say";
keep('pid', "$$\n");
my $select = IO::Select->new(\*STDIN);
my $buffer = '';
my $lines = 0;
my $is_open = 1;
while ($is_open) {
    exit 0 if -e "$dir/exit";
    if (-e "$dir/kill") {
        unlink "$dir/kill";
        kill 'KILL', $$;
    }
    if ($select->can_read(0.02)) {
        my $read = sysread(STDIN, my $chunk, 1 << 20);
        $is_open = 0 if !$read;
        $buffer .= $chunk if $read;
        while ($buffer =~ s/^([^\n]*)\n//) {
            my $line = $1;
            $lines += 1;
            if ($lines == 1) {
                keep('program.json', "$line\n");
                next;
            }
            if ($lines == 2) {
                keep('init.json', "$line\n");
                my $ready = slurp("$dir/ready.json")
                  // '{"type":"ready","pluginDir":"/fake/plugin","rendezvous":"/fake/s.json","cli":"2.1.330","marketplace":null,"claimed":false}';
                chomp $ready;
                print "$ready\n";
                next;
            }
            keep('commands.jsonl', "$line\n");
            my $command = eval { decode_json($line) } or next;
            my $type = $command->{type} // '';
            if ($type eq 'fill_prompt') {
                my $is_held = -e "$dir/dialog";
                say_line({type => 'event', event => {kind => 'prompt_filled',
                    requestId => $command->{requestId},
                    isFilled => $is_held ? JSON::PP::false : JSON::PP::true,
                    refusal => $is_held ? 'dialog' : undef}});
            } elsif ($type eq 'image') {
                say_line({type => 'image_saved', id => $command->{id},
                    path => "/fake/images/$command->{id}.$command->{ext}"});
            }
        }
    }
    opendir(my $says, "$dir/say") or next;
    my @names = sort grep { !/^\./ && !/\.tmp$/ } readdir $says;
    closedir $says;
    for my $name (@names) {
        my $text = slurp("$dir/say/$name");
        unlink "$dir/say/$name";
        next unless defined $text;
        print $text;
        heard($_) for split /\n/, $text;
    }
}
