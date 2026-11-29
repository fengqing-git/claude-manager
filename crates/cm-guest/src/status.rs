use russh::Sig;

/// How a guest process ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExitStatus {
    Code(u32),
    Signal {
        name: String,
        core_dumped: bool,
    },
    /// The channel closed without a status, e.g. because the connection dropped.
    Lost,
}

impl ExitStatus {
    pub fn is_success(&self) -> bool {
        *self == Self::Code(0)
    }

    pub(crate) fn from_signal(signal: &Sig, core_dumped: bool) -> Self {
        Self::Signal {
            name: signal_name(signal).to_owned(),
            core_dumped,
        }
    }
}

pub(crate) fn signal_name(signal: &Sig) -> &str {
    match signal {
        Sig::ABRT => "ABRT",
        Sig::ALRM => "ALRM",
        Sig::FPE => "FPE",
        Sig::HUP => "HUP",
        Sig::ILL => "ILL",
        Sig::INT => "INT",
        Sig::KILL => "KILL",
        Sig::PIPE => "PIPE",
        Sig::QUIT => "QUIT",
        Sig::SEGV => "SEGV",
        Sig::TERM => "TERM",
        Sig::USR1 => "USR1",
        Sig::Custom(name) => name,
    }
}
