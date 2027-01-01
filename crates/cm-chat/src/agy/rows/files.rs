//! `write_file` and `edit_file`, as Claude's `Write` and `Edit` show theirs.

use cm_chat_proto::{FileChange, ToolCall, ToolDetail};
use serde_json::{Value, json};

use crate::agy::call::{Call, Written};
use crate::agy::wire::{list, text};

pub(super) fn written(call: &Call) -> Value {
    json!({ "file_path": call.args.get("Path"), "content": call.args.get("Content") })
}

/// The one change it makes, or the several, one behind the other. `agy` makes each of them at every
/// place in the file that reads so, and takes nothing that would hold it to one.
pub(super) fn edited(call: &Call) -> Value {
    let several = list(&call.args, "Edits");
    let side = |key: &str| match text(&call.args, key) {
        Some(side) => side.to_owned(),
        None => {
            let sides = several.iter().filter_map(|edit| text(edit, key));
            sides.collect::<Vec<_>>().join("\n")
        }
    };
    json!({
        "file_path": call.args.get("Path"),
        "old_string": side("Target"),
        "new_string": side("Replacement"),
        "replace_all": true,
    })
}

/// What it made of the file.
pub(super) fn end(call: &Call, shown: &mut ToolCall) {
    let Some(written) = &call.written else {
        return;
    };
    let Written {
        path,
        is_new_file,
        diff,
    } = written;
    shown.file_change = Some(FileChange {
        path: path.clone(),
        added: diff.added,
        removed: diff.removed,
        is_created: *is_new_file,
    });
    shown.detail = Some(ToolDetail::Patch {
        path: path.clone(),
        hunks: diff.hunks.clone(),
        is_new_file: *is_new_file,
        cut_lines: diff.cut_lines,
    });
}
