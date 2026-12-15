//! Where a type stands in the daemon's sources, which say what TypeScript leaves out and where
//! something is wrong.

use std::fmt;

use crate::rust::{Scalar, Sources};
use crate::ts::Ts;
use crate::types::TypeError;

#[derive(Clone, Copy)]
pub struct Place<'a> {
    pub ty: &'a str,
    pub case: Option<&'a str>,
    pub field: Option<&'a str>,
}

impl Place<'_> {
    pub fn scalar(self, sources: &Sources) -> Option<Scalar> {
        match self.field {
            Some(field) => sources.field(self.ty, self.case, field),
            None => sources.wrapped(self.ty, self.case),
        }
    }

    pub fn unsupported(self, what: &Ts) -> TypeError {
        TypeError::Unsupported {
            place: self.to_string(),
            what: format!("{what:?}"),
        }
    }
}

impl fmt::Display for Place<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.ty)?;
        for part in self.case.iter().chain(&self.field) {
            write!(f, ".{part}")?;
        }
        Ok(())
    }
}
