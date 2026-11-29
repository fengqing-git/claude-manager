//! Each parser with the rows it reads, what it concludes, and when a fresh tail is enough for
//! it, for comparing what it concludes on the screen with what it concludes on xterm's rows.

use cm_chat_screen::confirm_dialog::{self, dialog_at_bottom};
use cm_chat_screen::fast_mode::{self, FastScreen};
use cm_chat_screen::image_marker::{self, attached_images};
use cm_chat_screen::mode_footer::{self, parse_mode};
use cm_chat_screen::model_dialog::{self, parse_model_dialog};
use cm_chat_screen::ultracode::{self, find_outcomes};
use cm_chat_screen::{Screen, TrustedTail};

/// What a parser concluded, in the shape that says how a fresh tail may differ from the whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Conclusion {
    /// The same on a fresh tail as on the whole one.
    Exact(String),
    /// A count that leaves out what older rows above the fresh ones hold.
    AtMost(usize),
    /// Lists in screen order that leave out the older entries above the fresh rows.
    Suffixes(Vec<Vec<String>>),
}

impl Conclusion {
    /// Whether a reading of `self` agrees with xterm's `whole` one: equal for a whole tail, and
    /// for a fresh one what the fresh rows can say of it.
    pub fn agrees(&self, xterm: &Conclusion, is_fresh: bool) -> bool {
        match (self, xterm) {
            (Self::AtMost(seen), Self::AtMost(all)) if is_fresh => seen <= all,
            (Self::Suffixes(seen), Self::Suffixes(all)) if is_fresh => {
                seen.len() == all.len()
                    && seen.iter().zip(all).all(|(seen, all)| all.ends_with(seen))
            }
            _ => self == xterm,
        }
    }
}

pub struct Parser {
    pub name: &'static str,
    pub rows: usize,
    pub conclude: fn(&str) -> Conclusion,
    pub is_fresh_enough: fn(&str) -> bool,
}

fn listed<T: std::fmt::Debug>(items: &[T]) -> Vec<String> {
    items.iter().map(|item| format!("{item:?}")).collect()
}

pub const PARSERS: [Parser; 6] = [
    Parser {
        name: "mode",
        rows: mode_footer::TAIL_ROWS,
        conclude: |tail| Conclusion::Exact(format!("{:?}", parse_mode(tail))),
        is_fresh_enough: mode_footer::is_fresh_enough,
    },
    Parser {
        name: "images",
        rows: image_marker::TAIL_ROWS,
        conclude: |tail| Conclusion::AtMost(attached_images(tail)),
        is_fresh_enough: image_marker::is_fresh_enough,
    },
    Parser {
        name: "dialog",
        rows: confirm_dialog::TAIL_ROWS,
        conclude: |tail| Conclusion::Exact(format!("{:?}", dialog_at_bottom(tail))),
        is_fresh_enough: confirm_dialog::is_fresh_enough,
    },
    Parser {
        name: "models",
        rows: model_dialog::TAIL_ROWS,
        conclude: |tail| Conclusion::Exact(format!("{:?}", parse_model_dialog(tail))),
        is_fresh_enough: model_dialog::is_fresh_enough,
    },
    Parser {
        name: "ultracode",
        rows: ultracode::TAIL_ROWS,
        conclude: |tail| Conclusion::Suffixes(vec![listed(&find_outcomes(tail))]),
        is_fresh_enough: ultracode::is_fresh_enough,
    },
    Parser {
        name: "fast",
        rows: fast_mode::TAIL_ROWS,
        conclude: |tail| {
            let FastScreen { words, refusals } = FastScreen::read(tail);
            Conclusion::Suffixes(vec![listed(&words), refusals])
        },
        is_fresh_enough: fast_mode::is_fresh_enough,
    },
];

/// Where a reading came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Whole,
    Fresh,
}

/// What the parser may read now: the whole tail when it is redrawn, else, with `is_fresh_on`,
/// a fresh tail that is enough for it; none otherwise.
pub fn readable(screen: &Screen, parser: &Parser, is_fresh_on: bool) -> Option<(Source, String)> {
    match screen.trusted_tail(parser.rows)? {
        TrustedTail::Whole(tail) => Some((Source::Whole, tail)),
        TrustedTail::Fresh(fresh) if is_fresh_on && (parser.is_fresh_enough)(&fresh) => {
            Some((Source::Fresh, fresh))
        }
        TrustedTail::Fresh(_) => None,
    }
}
