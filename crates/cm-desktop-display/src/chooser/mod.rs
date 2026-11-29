//! Claude Desktop's folder chooser, answered by this computer's own picker: what a portal
//! request asks for, the folders Linux lists while the picker is open, and the answer Linux
//! gives back. The D-Bus side lives in `linux::portal`.

pub(crate) mod check;
pub(crate) mod floor;
pub(crate) mod home;
pub(crate) mod listing;
pub(crate) mod options;
pub(crate) mod requests;
pub(crate) mod uri;
