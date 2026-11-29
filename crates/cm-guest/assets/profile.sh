# Claude Manager: links opened from Linux are handed to the Mac.
export BROWSER=/usr/local/libexec/cm/open-url
# The account is held to one Claude Code release, so Claude Code must not update itself.
if [ -f /etc/cm/claude-version ]; then
    export DISABLE_AUTOUPDATER=1
fi
