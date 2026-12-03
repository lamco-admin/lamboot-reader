//! `grubenv` parser.
//!
//! `/boot/grub/grubenv` is a fixed-size (typically 1024 bytes) file
//! written by `grub-editenv`. The first line is the magic header,
//! subsequent lines are `key=value` pairs, and the remainder is padded
//! with `#` to the fixed size. GRUB itself reads this file at boot to
//! resolve `${saved_entry}`, `${next_entry}`, and `recordfail` - all
//! three of which affect which menuentry actually boots.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::Serialize;
use thiserror::Error;

pub const GRUBENV_MAGIC: &str = "# GRUB Environment Block";

/// Parsed grubenv contents. Keys are surfaced both as typed accessors
/// for the three lamboot cares about, and as a raw map for diagnostics.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct GrubEnv {
    /// `saved_entry` - the entry ID GRUB will boot when
    /// `GRUB_DEFAULT=saved`.
    pub saved_entry: Option<String>,

    /// `next_entry` - one-shot override. GRUB clears this after boot.
    /// Set by `grub-reboot <id>`.
    pub next_entry: Option<String>,

    /// `recordfail` - set by GRUB at boot start, cleared by
    /// `grub-set-default` (via the success service) on a successful
    /// boot. When set, GRUB shows the menu and tries the previous
    /// known-good entry.
    pub recordfail: Option<String>,

    /// All key/value pairs from the file. Stable order via BTreeMap.
    pub raw: BTreeMap<String, String>,
}

#[derive(Debug, Error)]
pub enum GrubEnvError {
    #[error("could not read grubenv at {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },

    #[error("grubenv missing GRUB magic header (got: {got:?})")]
    MissingMagic { got: String },

    #[error("grubenv malformed assignment at line {line}: {snippet:?}")]
    Malformed { line: usize, snippet: String },
}

/// Parse a grubenv file from disk.
pub fn parse_grubenv(path: impl AsRef<Path>) -> Result<GrubEnv, GrubEnvError> {
    let p = path.as_ref();
    let text = fs::read_to_string(p).map_err(|source| GrubEnvError::Io {
        path: p.display().to_string(),
        source,
    })?;
    parse_grubenv_text(&text)
}

/// Parse from raw text.
pub fn parse_grubenv_text(text: &str) -> Result<GrubEnv, GrubEnvError> {
    let mut lines = text.lines();
    let first = lines.next().unwrap_or("");
    if !first.starts_with(GRUBENV_MAGIC) {
        return Err(GrubEnvError::MissingMagic {
            got: first.chars().take(64).collect(),
        });
    }

    let mut out = GrubEnv::default();
    for (idx, raw) in lines.enumerate() {
        // grubenv pads with `#` characters after the keys. Treat any
        // line that's pure `#` characters or empty as padding.
        let trimmed = raw.trim_end_matches('#');
        if trimmed.is_empty() {
            continue;
        }

        // grubenv contains no genuine comment lines (the header is the
        // only `#`-prefix line), so a `#` after the first line is
        // padding. But be defensive: skip comment-style lines.
        if trimmed.starts_with('#') {
            continue;
        }

        let Some(eq) = trimmed.find('=') else {
            return Err(GrubEnvError::Malformed {
                line: idx + 2, // +2: header + 0-indexed
                snippet: raw.to_string(),
            });
        };
        let key = trimmed[..eq].to_string();
        let value = trimmed[eq + 1..].to_string();

        match key.as_str() {
            "saved_entry" => out.saved_entry = Some(value.clone()),
            "next_entry" => out.next_entry = Some(value.clone()),
            "recordfail" => out.recordfail = Some(value.clone()),
            _ => {}
        }
        out.raw.insert(key, value);
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    const PVE2_GRUBENV: &str = include_str!("../tests/fixtures/pve2-grubenv");

    #[test]
    fn pve2_stock_grubenv_parses_clean() {
        // pve2's grubenv has nothing set - just the magic + padding.
        let env = parse_grubenv_text(PVE2_GRUBENV).expect("parse pve2 grubenv");
        assert_eq!(env.saved_entry, None);
        assert_eq!(env.next_entry, None);
        // recordfail may or may not be present depending on prior boot
        // health; on a stock fresh install it's absent.
        assert!(env.raw.is_empty() || env.raw.contains_key("recordfail"));
    }

    #[test]
    fn parses_saved_entry() {
        let text = format!(
            "{GRUBENV_MAGIC}\nsaved_entry=gnulinux-advanced-12345\n{}",
            "#".repeat(900)
        );
        let env = parse_grubenv_text(&text).unwrap();
        assert_eq!(env.saved_entry.as_deref(), Some("gnulinux-advanced-12345"));
    }

    #[test]
    fn parses_next_entry_and_recordfail() {
        let text = format!(
            "{GRUBENV_MAGIC}\nnext_entry=foo\nrecordfail=1\n{}",
            "#".repeat(500)
        );
        let env = parse_grubenv_text(&text).unwrap();
        assert_eq!(env.next_entry.as_deref(), Some("foo"));
        assert_eq!(env.recordfail.as_deref(), Some("1"));
    }

    #[test]
    fn missing_magic_errors() {
        let err = parse_grubenv_text("not grubenv\nfoo=bar\n").unwrap_err();
        assert!(matches!(err, GrubEnvError::MissingMagic { .. }));
    }

    #[test]
    fn malformed_line_errors() {
        let text = format!("{GRUBENV_MAGIC}\nthis-has-no-equals\n#####");
        let err = parse_grubenv_text(&text).unwrap_err();
        assert!(matches!(err, GrubEnvError::Malformed { .. }));
    }
}
