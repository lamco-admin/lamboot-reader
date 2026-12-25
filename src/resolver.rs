//! Default-entry resolver + cmdline-drift detector.
//!
//! Given a parsed [`crate::GrubCfg`], [`crate::GrubEnv`], and
//! [`crate::DefaultGrub`], [`resolve_default`] computes which menuentry
//! GRUB would actually boot, the question to ask before writing a Boot Loader
//! Specification entry or shadowing a kernel cmdline.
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

    /// Names the setting (`GRUB_DEFAULT`, `saved_entry` or `next_entry`) and
    /// its value when that value matched no menu item, so GRUB's first-item
    /// fallback applied. `None` when the selector matched, or when there was
    /// none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unmatched: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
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
    /// Nothing selected an entry (`GRUB_DEFAULT` empty, `saved` with nothing
    /// saved) or the selector matched no menu item: the first item, as GRUB
    /// does. [`ResolvedDefault::unmatched`] tells the two apart.
    Fallback,
}

#[derive(Debug, Error)]
#[non_exhaustive]
pub enum ResolveError {
    #[error("grub.cfg contains no menuentries - cannot resolve a default")]
    NoEntries,

    #[error(
        "{variable}={got:?} continues past an entry that isn't a submenu; GRUB's rule for that isn't modeled"
    )]
    NotFound { variable: &'static str, got: String },

    #[error(
        "{variable}={got:?} selects a submenu, not an entry; GRUB opens the submenu instead of booting an entry, so no single entry is the answer"
    )]
    SelectsSubmenu { variable: &'static str, got: String },

    /// The bracketed id starts the message so that a script can match it.
    #[error(
        "[blscfg-unread] grub.cfg loads boot entries from /boot/loader/entries through `blscfg`, and lamboot-reader doesn't read those yet, so it can't give an answer to trust; the entries are in /boot/loader/entries (on Fedora, `grubby --info=DEFAULT` shows the default one)"
    )]
    BlscfgUnread,
}

/// Resolve the menuentry GRUB would boot, applying GRUB's own
/// resolution rules:
///
/// 1. If `grubenv` has `next_entry` set, that wins (one-shot).
/// 2. Else if `/etc/default/grub` has `GRUB_DEFAULT=saved`, look up
///    `grubenv.saved_entry`.
/// 3. Else interpret `GRUB_DEFAULT` as a `>` path of indexes, ids or titles.
/// 4. Else, and whenever a selector matches nothing, take the first item of the
///    menu level being searched, as GRUB does ([`ResolvedDefault::unmatched`]
///    records the selector).
///
/// Where `grub.cfg` runs `blscfg`, the menu holds entries that aren't listed
/// here. The answer is given only when they can't change it: the chosen entry
/// stands above the `blscfg` line and the selector matched it. Otherwise, and
/// when no listed entry boots Linux, this is [`ResolveError::BlscfgUnread`].
///
/// All paths return the same `ResolvedDefault` shape so the CLI
/// and the hook code don't need to special-case.
pub fn resolve_default(
    cfg: &GrubCfg,
    env: &GrubEnv,
    default_grub: &DefaultGrub,
) -> Result<ResolvedDefault, ResolveError> {
    let Some(blscfg) = cfg.blscfg_line() else {
        return resolve_listed(cfg, env, default_grub);
    };
    if cfg.entries.iter().all(|entry| entry.kernel.is_none()) {
        return Err(ResolveError::BlscfgUnread);
    }
    let answer = resolve_listed(cfg, env, default_grub)?;
    if answer.unmatched.is_some() || answer.entry.line > blscfg {
        return Err(ResolveError::BlscfgUnread);
    }
    Ok(answer)
}

/// The selection over the entries `grub.cfg` spells out.
fn resolve_listed(
    cfg: &GrubCfg,
    env: &GrubEnv,
    default_grub: &DefaultGrub,
) -> Result<ResolvedDefault, ResolveError> {
    if cfg.entries.is_empty() {
        return Err(ResolveError::NoEntries);
    }

    if let Some(next) = env.next_entry.as_deref().filter(|n| !n.is_empty()) {
        let (i, matched) = select(cfg, next, "next_entry")?;
        return Ok(resolved(
            cfg,
            i,
            if matched {
                ResolveReason::NextEntry
            } else {
                ResolveReason::Fallback
            },
            unmatched_note(matched, "next_entry", next),
        ));
    }

    let raw_default = default_grub.default.trim();

    if raw_default == "saved" {
        let Some(saved) = env.saved_entry.as_deref().filter(|s| !s.is_empty()) else {
            return Ok(resolved(cfg, 0, ResolveReason::Fallback, None));
        };
        let (i, matched) = select(cfg, saved, "saved_entry")?;
        return Ok(resolved(
            cfg,
            i,
            if matched {
                ResolveReason::SavedEntry
            } else {
                ResolveReason::Fallback
            },
            unmatched_note(matched, "saved_entry", saved),
        ));
    }

    if raw_default.is_empty() {
        return Ok(resolved(cfg, 0, ResolveReason::Fallback, None));
    }

    let (i, matched) = select(cfg, raw_default, "GRUB_DEFAULT")?;
    let reason = if !matched {
        ResolveReason::Fallback
    } else if split_path(raw_default).iter().all(|part| is_index(part)) {
        ResolveReason::NumericIndex
    } else {
        ResolveReason::LiteralId
    };
    Ok(resolved(
        cfg,
        i,
        reason,
        unmatched_note(matched, "GRUB_DEFAULT", raw_default),
    ))
}

/// The literal `set default=` in `grub.cfg` when it disagrees with
/// `GRUB_DEFAULT` in `/etc/default/grub`, which means the file was generated
/// from older settings. [`resolve_default`] answers for `/etc/default/grub`
/// (what the next `update-grub` writes) and never from `grub.cfg`'s own
/// default, which GRUB itself follows. A default that refers to a variable
/// (`${saved_entry}`) can't be compared and isn't reported.
pub fn stale_cfg_default<'a>(cfg: &'a GrubCfg, default_grub: &DefaultGrub) -> Option<&'a str> {
    let in_cfg = cfg.variables.get("default")?.trim();
    if in_cfg.contains('$') {
        return None;
    }
    fn normalize(value: &str) -> &str {
        if value.is_empty() { "0" } else { value }
    }
    let configured = normalize(default_grub.default.trim());
    (normalize(in_cfg) != configured).then_some(in_cfg)
}

fn resolved(
    cfg: &GrubCfg,
    entry: usize,
    reason: ResolveReason,
    unmatched: Option<String>,
) -> ResolvedDefault {
    ResolvedDefault {
        entry: cfg.entries[entry].clone(),
        reason,
        unmatched,
    }
}

fn unmatched_note(matched: bool, variable: &str, value: &str) -> Option<String> {
    (!matched).then(|| format!("{variable}={value:?} matched no menu item"))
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

/// Find the entry a selector names, as GRUB reads it, and whether it matched.
/// Each part of a `>` path picks one item of the current menu level by
/// position, id or title, and every part but the last must be a submenu. A part
/// that matches nothing leaves GRUB with the first item of the level it was
/// searching (measured with grub-emu 2.12), which is what comes back with
/// `false`. A lone id that exists only inside a submenu matches nothing at the
/// top level.
fn select(
    cfg: &GrubCfg,
    spec: &str,
    variable: &'static str,
) -> Result<(usize, bool), ResolveError> {
    let path = split_path(spec);
    let top = top_level_menu(cfg);
    let mut items: &[MenuItem] = &top;
    for (n, part) in path.iter().enumerate() {
        let last = n + 1 == path.len();
        let found = if is_index(part) {
            part.parse::<usize>().ok().and_then(|idx| items.get(idx))
        } else {
            items
                .iter()
                .find(|item| item_id(cfg, item) == Some(part.as_str()))
                .or_else(|| {
                    items
                        .iter()
                        .find(|item| item_title(cfg, item) == part.as_str())
                })
        };
        let (item, matched) = match found {
            Some(item) => (item, true),
            None => match items.first() {
                Some(first) => (first, false),
                None => {
                    return Err(ResolveError::NotFound {
                        variable,
                        got: spec.to_string(),
                    });
                }
            },
        };
        match item {
            MenuItem::Entry(i) if last || !matched => return Ok((*i, matched)),
            MenuItem::Entry(_) => {
                return Err(ResolveError::NotFound {
                    variable,
                    got: spec.to_string(),
                });
            }
            MenuItem::Submenu(sub) if matched && !last => items = &sub.items,
            MenuItem::Submenu(_) => {
                return Err(ResolveError::SelectsSubmenu {
                    variable,
                    got: spec.to_string(),
                });
            }
        }
    }
    Err(ResolveError::NotFound {
        variable,
        got: spec.to_string(),
    })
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
        let submenu_id = cfg
            .entries
            .iter()
            .find_map(|e| e.submenu_id.clone())
            .unwrap();
        env.next_entry = Some(format!("{submenu_id}>{target_id}"));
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
    fn resolve_default_index_out_of_range_falls_back_to_the_first_item() {
        let cfg = parse_grub_cfg_text(PVE2_GRUB_CFG).unwrap();
        let env = parse_grubenv_text(PVE2_GRUBENV).unwrap();
        let mut dg = parse_default_grub_text(PVE2_DEFAULT_GRUB).unwrap();
        dg.default = "99999".into();
        let r = resolve_default(&cfg, &env, &dg).unwrap();
        assert_eq!(r.reason, ResolveReason::Fallback);
        assert_eq!(r.entry.title, "Proxmox VE GNU/Linux");
        assert_eq!(
            r.unmatched.as_deref(),
            Some("GRUB_DEFAULT=\"99999\" matched no menu item")
        );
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
