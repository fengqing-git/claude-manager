#!/usr/bin/perl
# Plays Claude Code in a chat's terminal in the fake build, as `SCRIPTED_CLAUDE`: for the tests and
# for conversations played from a folder (`CM_FAKE_CHATS`, see mod.rs). Each run keeps its pid
# (`claude-N.pid`), its arguments (`claude-N.args`), its `CLAUDE_CONFIG_DIR` (`claude-N.place`) and every byte typed (`claude-N.input`) in the
# folder below, and draws a prompt box with the permission mode's footer: Shift+Tab moves the mode,
# a paste goes into the box (an image's path as `[Image #N]`), Enter sends it (`/model` opens
# the model dialog), Esc closes the dialog, and arrow keys do nothing (a screen the test draws
# answers them). Files the test drops into `screen-N/` are printed
# as they are, but `<name>.flood` prints as many MiB of lines as it says, then `FLOOD-DONE`.
# While `claude-N.hold` exists the model dialog `/model` opens is drawn only once it is gone.
# `claude-N.exit` ends it, and `claude-N.kill` makes it kill itself by its own pid. Started while
# `claude-N.stubborn` exists, it ignores its terminal's hangup, as a program slow to end on it.
use strict;
use warnings;
use IO::Handle;
use IO::Select;
use JSON::PP;

my $dir = '__CTL__';
STDOUT->autoflush(1);
my $run = 1;
# Several may start at once: each claims its number with a folder only one can make.
$run += 1 while -e "$dir/claude-$run.args" || !mkdir("$dir/claim-$run");
$SIG{HUP} = 'IGNORE' if -e "$dir/claude-$run.stubborn";
open(my $pid, '>', "$dir/claude-$run.pid") or die;
print $pid "$$\n";
close $pid;
open(my $place, '>', "$dir/claude-$run.place") or die;
print $place ($ENV{CLAUDE_CONFIG_DIR} // '');
close $place;
open(my $args, '>', "$dir/claude-$run.args.tmp") or die;
print $args encode_json(\@ARGV);
close $args;
rename("$dir/claude-$run.args.tmp", "$dir/claude-$run.args");
mkdir "$dir/screen-$run";
system('stty raw -echo 2>/dev/null');

my @cycle = ('default', 'acceptEdits', 'plan', 'auto');
my %footer = (
    default => '? for shortcuts',
    acceptEdits => "\x{23f5}\x{23f5} accept edits on (shift+tab to cycle)",
    plan => "\x{23f8} plan mode on (shift+tab to cycle)",
    auto => "\x{23f5}\x{23f5} auto mode on (shift+tab to cycle)",
);
my $mode = 'default';
for my $index (0 .. $#ARGV - 1) {
    $mode = $ARGV[$index + 1] if $ARGV[$index] eq '--permission-mode';
}
my $box = '';
my $is_dialog = 0;
my $is_dialog_held = 0;
my $images = 0;
my $rule = "\x{2500}" x 40;
binmode STDOUT, ':utf8';

sub draw {
    print "\e[H\e[2J$rule\r\n\x{276f} $box\r\n$rule\r\n  $footer{$mode}";
}

sub dialog {
    print "\e[H\e[2J\x{276f} /model\r\n\r\n Select model\r\n"
      . " Switch between Claude models. Your pick becomes the default for new sessions.\r\n\r\n"
      . " \x{276f} 1. Default (recommended) \x{2714}  Use the default model (currently Opus 5.5)\r\n"
      . "   2. Opus                     Opus 5.5 \x{b7} Best for everyday, complex tasks\r\n"
      . "   3. Sonnet                   Sonnet 5.5 \x{b7} Efficient for routine tasks\r\n\r\n"
      . " Enter to set as default \x{b7} s to set this session only \x{b7} Esc to cancel";
}

sub keep {
    open(my $out, '>>:raw', "$dir/claude-$run.input") or die;
    print $out $_[0];
    close $out;
}

sub flood {
    my ($mib) = @_;
    my $line = ("x" x 70) . "\r\n";
    my $chunk = $line x 900;
    my $left = $mib * 1024 * 1024;
    while ($left > 0) {
        print $chunk;
        $left -= length $chunk;
    }
    print "FLOOD-DONE\r\n";
}

draw();
my $select = IO::Select->new(\*STDIN);
my $typed = '';
while (1) {
    kill 'KILL', $$ if -e "$dir/claude-$run.kill";
    if (-e "$dir/claude-$run.exit") {
        my $code = do { open(my $in, '<', "$dir/claude-$run.exit"); local $/; <$in> } // 0;
        exit($code + 0);
    }
    if ($select->can_read(0.02)) {
        my $read = sysread(STDIN, my $chunk, 65536);
        exit 0 if !$read;
        keep($chunk);
        $typed .= $chunk;
    }
    while (length $typed) {
        if ($typed =~ s/^\e\[200~(.*?)\e\[201~//s) {
            my $pasted = $1;
            if ($pasted =~ m{^/fake/images/[^/ ]+$}) {
                $images += 1;
                $box .= "[Image #$images] ";
            } else {
                $box .= $pasted;
            }
            draw() if !$is_dialog;
        } elsif ($typed =~ s/^\e\[Z//) {
            my ($at) = grep { $cycle[$_] eq $mode } 0 .. $#cycle;
            $mode = $cycle[(($at // 0) + 1) % @cycle];
            draw();
        } elsif ($typed =~ s/^\r//) {
            if ($box =~ /^\/model\s*$/) {
                $is_dialog = 1;
                if (-e "$dir/claude-$run.hold") {
                    $is_dialog_held = 1;
                } else {
                    dialog();
                }
            } else {
                print "\r\n> $box\r\n";
                draw();
            }
            $box = '';
        } elsif ($typed =~ s/^\e\[[AB]//) {
            # An arrow key: a dialog the test draws moves its cursor; nothing else does.
        } elsif ($typed =~ /^\e\[20/ && length $typed < 6) {
            last;
        } elsif ($typed =~ s/^\e//) {
            $is_dialog = 0;
            $is_dialog_held = 0;
            draw();
        } else {
            $typed =~ s/^.//s;
        }
    }
    if ($is_dialog_held && !-e "$dir/claude-$run.hold") {
        $is_dialog_held = 0;
        dialog();
    }
    opendir(my $screens, "$dir/screen-$run") or next;
    my @names = sort grep { !/^\./ && !/\.tmp$/ } readdir $screens;
    closedir $screens;
    for my $name (@names) {
        my $path = "$dir/screen-$run/$name";
        my $text = do { open(my $in, '<:raw', $path); local $/; <$in> };
        unlink $path;
        next if !defined $text;
        if ($name =~ /\.flood$/) {
            binmode STDOUT, ':raw';
            flood($text + 0);
            binmode STDOUT, ':utf8';
        } else {
            binmode STDOUT, ':raw';
            print $text;
            binmode STDOUT, ':utf8';
        }
    }
}
