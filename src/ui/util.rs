// SPDX-License-Identifier: GPL-3.0-only
//! Errors in plain words.

/// The failure `err` in plain words.
pub fn humanize(err: &anyhow::Error) -> String {
    crate::data::http::describe(err)
}
