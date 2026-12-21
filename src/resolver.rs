//! Default-entry resolver + cmdline-drift detector.
//!
//! Given a parsed [`crate::GrubCfg`], [`crate::GrubEnv`], and
//! [`crate::DefaultGrub`], [`resolve_default`] computes which menuentry
//! GRUB would actually boot - exactly the question the install tool +
//! the cmdline-sync hook need to ask before they write a BLS entry or
//! shadow a kernel cmdline.
//!
//! [`compare_cmdline`] then takes that resolved entry plus the
//! `/etc/default/grub` cmdline composition and reports drift between
//! what GRUB would boot and what the operator declared. Drift here
//! means: GRUB regenerated the menu via update-grub against a stale
//! cmdline, or the operator changed `/etc/default/grub` without
//! re-running update-grub, or something else wrote a menuentry behind
//! GRUB's back.

use serde::Serialize;
use thiserror::Error;

use crate::default_grub::DefaultGrub;
use crate::grubenv::GrubEnv;
use std::borrow::Cow;

use crate::parser::{GrubCfg, MenuEntry, MenuItem};

/// Outcome of resolving "which menuentry would GRUB boot?"
#[derive(Debug, Clone, Serialize)]
pub struct ResolvedDefault {
    /// Cloned copy of the menuentry GRUB would boot.
    pub entry: MenuEntry,

    /// How the resolver picked this entry - for diagnostics.
    pub reason: ResolveReason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ResolveReason {
    /// `next_entry` was set in grubenv (one-shot via `grub-reboot`).
    NextEntry,
    /// `GRUB_DEFAULT=saved` and `saved_entry` in grubenv pointed here.
    SavedEntry,
    /// `GRUB_DEFAULT=<id>` literal id resolved to this entry.
    LiteralId,
    /// `GRUB_DEFAULT=<n>` numeric index resolved to this entry's
    /// position in the entries list (0-based).
    NumericIndex,
    /// `GRUB_DEFAULT` was empty / absent - fall back to first entry.
    Fallback,
}

#[derive(Debug, Error)]
pub enum ResolveError {
    #[error("grub.cfg contains no menuentries - cannot resolve a default")]
    NoEntries,

    #[error("GRUB_DEFAULT={got:?} did not match any menuentry id or numeric index in grub.cfg")]
    NotFound { got: String },

    #[error(
        "grub.cfg has only {count} menu items at that level; numeric default {idx} is out of range"
    )]
    IndexOutOfRange { idx: usize, count: usize },

    #[error(
        "GRUB_DEFAULT={got:?} selects a submenu, not an entry; GRUB would open it instead of booting"
    )]
    SelectsSubmenu { got: String },
}

/// Resolve the menuentry GRUB would boot, applying GRUB's own
/// resolution rules:
///
/// 1. If `grubenv` has `next_entry` set, that wins (one-shot).
/// 2. Else if `/etc/default/grub` has `GRUB_DEFAULT=saved`, look up
///    `grubenv.saved_entry`.
/// 3. Else interpret `GRUB_DEFAULT` as either a numeric index (digits
///    only) or a literal id.
/// 4. Else fall back to entry index 0.
///
/// All four paths return the same `ResolvedDefault` shape so the CLI
/// and the hook code don't need to special-case.
pub fn resolve_default(
    cfg: &GrubCfg,
    env: &GrubEnv,
    default_grub: &DefaultGrub,
) -> Result<ResolvedDefault, ResolveError> {
    if cfg.entries.is_empty() {
        return Err(ResolveError::NoEntries);
    }

    // 1. next_entry one-shot.
    if let Some(next) = &env.next_entry {
        if !next.is_empty() {
            let i = select(cfg, next)?;
            return Ok(ResolvedDefault {
                entry: cfg.entries[i].clone(),
                reason: ResolveReason::NextEntry,
            });
        }
    }

    let raw_default = default_grub.default.trim();

    // 2. GRUB_DEFAULT=saved → grubenv saved_entry
    if raw_default == "saved" {
        if let Some(saved) = &env.saved_entry {
            let i = select(cfg, saved)?;
            return Ok(ResolvedDefault {
                entry: cfg.entries[i].clone(),
                reason: ResolveReason::SavedEntry,
            });
        }
        // Saved but nothing saved yet → fall back to first entry.
        return Ok(ResolvedDefault {
            entry: cfg.entries[0].clone(),
            reason: ResolveReason::Fallback,
        });
    }

    // 3. Numeric index or literal id, or empty → fallback.
    if raw_default.is_empty() {
        return Ok(ResolvedDefault {
            entry: cfg.entries[0].clone(),
            reason: ResolveReason::Fallback,
        });
    }

    let i = select(cfg, raw_default)?;
    let numeric = split_path(raw_default).iter().all(|part| is_index(part));
    Ok(ResolvedDefault {
        entry: cfg.entries[i].clone(),
        reason: if numeric {
            ResolveReason::NumericIndex
        } else {
            ResolveReason::LiteralId
        },
    })
}

fn is_index(part: &str) -> bool {
    !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())
}

/// Split a `GRUB_DEFAULT`, `saved_entry` or `next_entry` value into the path
/// of selectors it names. `>` goes one submenu deeper, and a backslash makes
/// the next character literal, so a title containing `>` can be written `\>`.
fn split_path(spec: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut chars = spec.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let (Some(next), Some(part)) = (chars.next(), parts.last_mut()) {
                    part.push(next);
                }
            }
            '>' => parts.push(String::new()),
            other => {
                if let Some(part) = parts.last_mut() {
                    part.push(other);
                }
            }
        }
    }
    parts
}

fn item_id<'a>(cfg: &'a GrubCfg, item: &'a MenuItem) -> Option<&'a str> {
    match item {
        MenuItem::Entry(i) => cfg.entries[*i].id.as_deref(),
        MenuItem::Submenu(s) => s.id.as_deref(),
    }
}

fn item_title<'a>(cfg: &'a GrubCfg, item: &'a MenuItem) -> &'a str {
    match item {
        MenuItem::Entry(i) => &cfg.entries[*i].title,
        MenuItem::Submenu(s) => &s.title,
    }
}

/// Find the entry a selector names, as GRUB reads it. Each part of a `>`
/// path picks one item of the current menu level by position, id or title,
/// and every part but the last must be a submenu. A lone id that only exists
/// inside a submenu is accepted too, since `grub-reboot` users write it that
/// way.
fn select(cfg: &GrubCfg, spec: &str) -> Result<usize, ResolveError> {
    let not_found = || ResolveError::NotFound {
        got: spec.to_string(),
    };
    let path = split_path(spec);
    let top = top_level_menu(cfg);
    let mut items: &[MenuItem] = &top;
    for (n, part) in path.iter().enumerate() {
        let last = n + 1 == path.len();
        let item = if is_index(part) {
            let idx: usize = part.parse().map_err(|_| not_found())?;
            items.get(idx).ok_or(ResolveError::IndexOutOfRange {
                idx,
                count: items.len(),
            })?
        } else {
            let by_id = items
                .iter()
                .find(|item| item_id(cfg, item) == Some(part.as_str()));
            let found = by_id.or_else(|| {
                items
                    .iter()
                    .find(|item| item_title(cfg, item) == part.as_str())
            });
            match found {
                Some(item) => item,
                None if path.len() == 1 => {
                    return cfg
                        .entries
                        .iter()
                        .position(|e| e.id.as_deref() == Some(part.as_str()))
                        .ok_or_else(not_found);
                }
                None => return Err(not_found()),
            }
        };
        match item {
            MenuItem::Entry(i) if last => return Ok(*i),
            MenuItem::Entry(_) => return Err(not_found()),
            MenuItem::Submenu(_) if last => {
                return Err(ResolveError::SelectsSubmenu {
                    got: spec.to_string(),
                });
            }
            MenuItem::Submenu(sub) => items = &sub.items,
        }
    }
    Err(not_found())
}

/// The menu tree, or the flat entry list as one level when a [`GrubCfg`] was
/// built by hand without one.
fn top_level_menu(cfg: &GrubCfg) -> Cow<'_, [MenuItem]> {
    if cfg.menu.is_empty() {
        return Cow::Owned((0..cfg.entries.len()).map(MenuItem::Entry).collect());
    }
    Cow::Borrowed(&cfg.menu)
}

/// Result of comparing the cmdline in a resolved menuentry with the
/// composition `/etc/default/grub` would have produced.
#[derive(Debug, Clone, Serialize)]
pub struct CmdlineDrift {
    /// The cmdline currently in grub.cfg for the resolved entry.
    pub effective: String,

    /// The cmdline `/etc/default/grub` would compose now
    /// (full_cmdline() for non-recovery, recovery_cmdline() for
    /// recovery entries).
    pub expected: String,

    /// True if the two are token-equivalent (order-insensitive,
    /// duplicate-tolerant). False if they differ.
    pub matches: bool,

    /// Tokens present in `effective` but missing from `expected`.
    pub extra_in_effective: Vec<String>,

    /// Tokens present in `expected` but missing from `effective`.
    pub missing_from_effective: Vec<String>,
}

impl CmdlineDrift {
    pub fn is_drift(&self) -> bool {
        !self.matches
    }
}

/// Compare a resolved entry's cmdline against what `/etc/default/grub`
/// would compose. Reports the drift in both directions.
///
/// Comparison is **token-set semantics**: each cmdline is split on
/// whitespace via shell-words, sorted, and compared as a sorted list.
/// `root=...` parameters are excluded because update-grub injects them
/// independently of `GRUB_CMDLINE_LINUX*` (from `GRUB_DISABLE_LINUX_UUID`
/// and the system's actual root device), so they're not drift signals.
pub fn compare_cmdline(entry: &MenuEntry, default_grub: &DefaultGrub) -> CmdlineDrift {
    let expected = if entry.is_recovery() {
        default_grub.recovery_cmdline()
    } else {
        default_grub.full_cmdline()
    };

    let effective_tokens = tokenize_cmdline(&entry.cmdline);
    let expected_tokens = tokenize_cmdline(&expected);

    let effective_set: std::collections::BTreeSet<_> = effective_tokens.iter().cloned().collect();
    let expected_set: std::collections::BTreeSet<_> = expected_tokens.iter().cloned().collect();

    let extra: Vec<_> = effective_set.difference(&expected_set).cloned().collect();
    let missing: Vec<_> = expected_set.difference(&effective_set).cloned().collect();

    CmdlineDrift {
        effective: entry.cmdline.clone(),
        expected,
        matches: extra.is_empty() && missing.is_empty(),
        extra_in_effective: extra,
        missing_from_effective: missing,
    }
}

fn is_variable_reference(tok: &str) -> bool {
    let Some(rest) = tok.strip_prefix('$') else {
        return false;
    };
    let name = rest
        .strip_prefix('{')
        .and_then(|braced| braced.strip_suffix('}'))
        .unwrap_or(rest);
    name.chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn tokenize_cmdline(s: &str) -> Vec<String> {
    shell_words::split(s)
        .unwrap_or_else(|_| s.split_whitespace().map(String::from).collect())
        .into_iter()
        .filter(|tok| {
            // A GRUB variable such as Ubuntu's $vt_handoff is expanded by GRUB
            // when the entry boots. /etc/default/grub never carries it, so
            // comparing it would report drift on every run.
            if is_variable_reference(tok) {
                return false;
            }
            // root=... and ro / rw are injected by update-grub from the
            // system's actual mount table, not from GRUB_CMDLINE_*. Drop
            // them so they don't register as drift.
            !tok.starts_with("root=") && tok != "ro" && tok != "rw"
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::default_grub::parse_default_grub_text;
    use crate::grubenv::parse_grubenv_text;
    use crate::parser::parse_grub_cfg_text;
    use pretty_assertions::assert_eq;

    const PVE2_GRUB_CFG: &str = include_str!("../tests/fixtures/pve2-grub.cfg");
    const PVE2_DEFAULT_GRUB: &str = include_str!("../tests/fixtures/pve2-default-grub");
    const PVE2_GRUBENV: &str = include_str!("../tests/fixtures/pve2-grubenv");

    #[test]
    fn resolve_default_pve2_picks_first_entry() {
        let cfg = parse_grub_cfg_text(PVE2_GRUB_CFG).unwrap();
        let env = parse_grubenv_text(PVE2_GRUBENV).unwrap();
        let dg = parse_default_grub_text(PVE2_DEFAULT_GRUB).unwrap();
        let resolved = resolve_default(&cfg, &env, &dg).unwrap();
        assert_eq!(resolved.reason, ResolveReason::NumericIndex);
        assert_eq!(resolved.entry.title, "Proxmox VE GNU/Linux");
    }

    #[test]
    fn resolve_default_next_entry_one_shot_wins() {
        let cfg = parse_grub_cfg_text(PVE2_GRUB_CFG).unwrap();
        let mut env = parse_grubenv_text(PVE2_GRUBENV).unwrap();
        let dg = parse_default_grub_text(PVE2_DEFAULT_GRUB).unwrap();
        // Pick a submenu entry id and ask grub-reboot semantics.
        let target_id = cfg
            .entries
            .iter()
            .find(|e| e.kind == crate::parser::MenuEntryKind::Sub)
            .unwrap()
            .id
            .clone()
            .unwrap();
        env.next_entry = Some(target_id.clone());
        let r = resolve_default(&cfg, &env, &dg).unwrap();
        assert_eq!(r.reason, ResolveReason::NextEntry);
        assert_eq!(r.entry.id.as_deref(), Some(target_id.as_str()));
    }

    #[test]
    fn resolve_default_saved_falls_back_when_nothing_saved() {
        let cfg = parse_grub_cfg_text(PVE2_GRUB_CFG).unwrap();
        let env = parse_grubenv_text(PVE2_GRUBENV).unwrap();
        let mut dg = parse_default_grub_text(PVE2_DEFAULT_GRUB).unwrap();
        dg.default = "saved".into();
        let r = resolve_default(&cfg, &env, &dg).unwrap();
        assert_eq!(r.reason, ResolveReason::Fallback);
        assert_eq!(r.entry.title, "Proxmox VE GNU/Linux");
    }

    #[test]
    fn resolve_default_literal_id_when_known() {
        let cfg = parse_grub_cfg_text(PVE2_GRUB_CFG).unwrap();
        let env = parse_grubenv_text(PVE2_GRUBENV).unwrap();
        let mut dg = parse_default_grub_text(PVE2_DEFAULT_GRUB).unwrap();
        dg.default = cfg.entries[0].id.clone().unwrap();
        let r = resolve_default(&cfg, &env, &dg).unwrap();
        assert_eq!(r.reason, ResolveReason::LiteralId);
    }

    #[test]
    fn resolve_default_index_out_of_range_errors() {
        let cfg = parse_grub_cfg_text(PVE2_GRUB_CFG).unwrap();
        let env = parse_grubenv_text(PVE2_GRUBENV).unwrap();
        let mut dg = parse_default_grub_text(PVE2_DEFAULT_GRUB).unwrap();
        dg.default = "99999".into();
        let err = resolve_default(&cfg, &env, &dg).unwrap_err();
        assert!(matches!(err, ResolveError::IndexOutOfRange { .. }));
    }

    #[test]
    fn compare_cmdline_pve2_matches() {
        let cfg = parse_grub_cfg_text(PVE2_GRUB_CFG).unwrap();
        let env = parse_grubenv_text(PVE2_GRUBENV).unwrap();
        let dg = parse_default_grub_text(PVE2_DEFAULT_GRUB).unwrap();
        let r = resolve_default(&cfg, &env, &dg).unwrap();
        let drift = compare_cmdline(&r.entry, &dg);
        assert!(
            drift.matches,
            "expected no drift; extra={:?} missing={:?} effective={:?} expected={:?}",
            drift.extra_in_effective, drift.missing_from_effective, drift.effective, drift.expected
        );
    }

    #[test]
    fn compare_cmdline_detects_added_token() {
        let cfg = parse_grub_cfg_text(PVE2_GRUB_CFG).unwrap();
        let env = parse_grubenv_text(PVE2_GRUBENV).unwrap();
        let mut dg = parse_default_grub_text(PVE2_DEFAULT_GRUB).unwrap();
        // Pretend the operator added a new arg in /etc/default/grub
        // but hasn't run update-grub yet.
        dg.cmdline_linux_default = format!("{} mitigations=off", dg.cmdline_linux_default);
        let r = resolve_default(&cfg, &env, &dg).unwrap();
        let drift = compare_cmdline(&r.entry, &dg);
        assert!(!drift.matches);
        assert!(
            drift
                .missing_from_effective
                .contains(&"mitigations=off".into())
        );
    }

    #[test]
    fn compare_cmdline_recovery_uses_recovery_cmdline() {
        let cfg = parse_grub_cfg_text(PVE2_GRUB_CFG).unwrap();
        let dg = parse_default_grub_text(PVE2_DEFAULT_GRUB).unwrap();
        let rec = cfg.entries.iter().find(|e| e.is_recovery()).unwrap();
        let drift = compare_cmdline(rec, &dg);
        // Recovery cmdline expected is just GRUB_CMDLINE_LINUX (empty
        // on pve2 stock), so effective should contain `single` and
        // `dis_ucode_ldr` as extras.
        assert!(drift.extra_in_effective.iter().any(|t| t == "single"));
    }
}
