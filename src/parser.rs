//! Parser for `grub.cfg`.
//!
//! Recursive-descent over the token stream from [`crate::lexer`]. The
//! output is a [`GrubCfg`] containing:
//!
//! * Every top-level `set <var>=<value>` (relevant to default resolution).
//! * Every [`MenuEntry`] (flattened across submenus), each with title,
//!   id, kernel path, initrd path, and cmdline.
//!
//! See [`crate`] module docs for the directives in/out of scope.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Serialize;
use thiserror::Error;

use crate::lexer::{LexError, Position, SpannedToken, Token, tokenize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum MenuEntryKind {
    /// Top-level `menuentry`.
    TopLevel,
    /// `menuentry` inside a `submenu`. The parent submenu's title and
    /// id are surfaced on the MenuEntry for navigation.
    Sub,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct MenuEntry {
    /// The display string between `menuentry` and `{`, after quote
    /// stripping. e.g. `"Proxmox VE GNU/Linux"`.
    pub title: String,

    /// The id token. GRUB uses the second positional after the title
    /// (after `$menuentry_id_option`). When present, this is the
    /// stable boot identifier; menu numbering is fragile across
    /// kernel installs.
    pub id: Option<String>,

    /// The `--class` values, in order. Useful for distinguishing
    /// recovery / advanced / OS-prober entries.
    pub classes: Vec<String>,

    /// The kernel path from `linux` or `linuxefi`. None if the entry
    /// has neither (rare; usually a non-Linux entry that doesn't
    /// belong to us anyway).
    pub kernel: Option<String>,

    /// The cmdline from `linux` / `linuxefi`, joined with single
    /// spaces. Empty when the entry has no kernel.
    pub cmdline: String,

    /// The initrd path from `initrd` or `initrdefi`.
    pub initrd: Option<String>,

    /// `TopLevel` vs `Sub`.
    pub kind: MenuEntryKind,

    /// Parent submenu title, if `kind == Sub`.
    pub submenu_title: Option<String>,

    /// Parent submenu id, if `kind == Sub`.
    pub submenu_id: Option<String>,

    /// 1-based line in the source file where the menuentry begins.
    pub line: usize,
}

impl MenuEntry {
    /// True for entries whose `--class recovery` flag is set, or whose
    /// id ends in `-recovery-<uuid>` (Proxmox naming convention).
    pub fn is_recovery(&self) -> bool {
        if self.classes.iter().any(|c| c == "recovery") {
            return true;
        }
        if let Some(id) = &self.id {
            // gnulinux-7.0.2-6-pve-recovery-<uuid>
            if id.contains("-recovery-") {
                return true;
            }
        }
        false
    }

    /// Extract `vmlinuz-X.Y.Z-distro` style version from the kernel
    /// path. Returns None when the path doesn't match the convention.
    pub fn kernel_version(&self) -> Option<&str> {
        let kernel = self.kernel.as_ref()?;
        let base = kernel.rsplit('/').next()?;
        base.strip_prefix("vmlinuz-")
    }
}

/// One item of GRUB's menu, in the order GRUB numbers them. A submenu counts as
/// a single item at its level, however many entries it holds.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MenuItem {
    /// Index into [`GrubCfg::entries`].
    Entry(usize),
    Submenu(Submenu),
}

/// A `submenu` block and the items inside it.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Submenu {
    pub title: String,
    pub id: Option<String>,
    /// 1-based line in the source file where the submenu begins.
    pub line: usize,
    pub items: Vec<MenuItem>,
}

/// A construct of GRUB's script language that this parser doesn't evaluate and
/// that can make the menu it reports differ from the one GRUB builds.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct UnsupportedConstruct {
    /// 1-based line in the source file.
    pub line: usize,
    /// What the construct is and what the tool does about it.
    pub message: String,
}

const BLSCFG_NOTE: &str =
    "`blscfg` builds menu entries from /boot/loader/entries; they aren't listed or counted";

#[derive(Debug, Clone, Default, Serialize)]
pub struct GrubCfg {
    /// Top-level `set <var>=<value>` assignments. Keys in stable order.
    /// Includes `default`, `timeout`, `root`, and anything else set
    /// outside of menuentry/submenu blocks.
    pub variables: BTreeMap<String, String>,

    /// Every menuentry, flattened across submenus. Order matches the
    /// grub.cfg's source order (relevant for `GRUB_DEFAULT=0` style
    /// numeric defaults).
    pub entries: Vec<MenuEntry>,

    /// The menu as GRUB numbers it: top-level entries and submenus in source
    /// order, with each submenu's items nested inside it. `GRUB_DEFAULT`
    /// indexes and `>` paths address this tree, not the flat `entries` list.
    pub menu: Vec<MenuItem>,

    /// Constructs the parser saw and doesn't evaluate (`function` bodies that
    /// define entries, `source`, `blscfg`, entries in several branches of an
    /// `if`), in file order. Empty for the files `grub-mkconfig` writes
    /// apart from the `custom.cfg` hook, which is left out on purpose.
    pub unsupported: Vec<UnsupportedConstruct>,

    /// Source file path, if parsed from disk. Useful for diagnostics.
    pub source: Option<PathBuf>,
}

impl GrubCfg {
    /// Find a menuentry by id (the stable selector). Linear scan -
    /// menus are small enough that this is the right complexity.
    pub fn entry_by_id(&self, id: &str) -> Option<&MenuEntry> {
        self.entries.iter().find(|e| e.id.as_deref() == Some(id))
    }

    /// Find by kernel version (e.g. `"6.17.13-11-pve"`). Returns the
    /// first non-recovery match, falling back to recovery if no
    /// normal entry exists.
    pub fn entry_by_kernel_version(&self, version: &str) -> Option<&MenuEntry> {
        self.entries
            .iter()
            .find(|e| e.kernel_version() == Some(version) && !e.is_recovery())
            .or_else(|| {
                self.entries
                    .iter()
                    .find(|e| e.kernel_version() == Some(version))
            })
    }

    /// The line of the first `blscfg` command, which adds menu entries at that
    /// point of the menu from files this parser doesn't read.
    pub fn blscfg_line(&self) -> Option<usize> {
        self.unsupported
            .iter()
            .find(|construct| construct.message == BLSCFG_NOTE)
            .map(|construct| construct.line)
    }

    /// All distinct kernel versions in source order.
    pub fn kernel_versions(&self) -> Vec<String> {
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for e in &self.entries {
            if let Some(v) = e.kernel_version() {
                if seen.insert(v.to_string()) {
                    out.push(v.to_string());
                }
            }
        }
        out
    }
}

#[derive(Debug, Error)]
pub enum GrubCfgError {
    #[error("could not read grub.cfg at {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },

    #[error("lexer error: {0}")]
    Lex(#[from] LexError),

    #[error("unexpected `{tok}` at line {line}, column {col}: {msg}")]
    Unexpected {
        tok: String,
        line: usize,
        col: usize,
        msg: String,
    },

    #[error("unexpected end of input while parsing {context}")]
    UnexpectedEof { context: String },

    #[error("unsupported GRUB directive `{directive}` at line {line}: {reason}")]
    Unsupported {
        directive: String,
        line: usize,
        reason: String,
    },
}

pub fn parse_grub_cfg(path: impl AsRef<Path>) -> Result<GrubCfg, GrubCfgError> {
    let p = path.as_ref();
    let text = crate::input_file::read_text(p).map_err(|source| GrubCfgError::Io {
        path: p.display().to_string(),
        source,
    })?;
    let mut cfg = parse_grub_cfg_text(&text)?;
    cfg.source = Some(p.to_path_buf());
    Ok(cfg)
}

pub fn parse_grub_cfg_text(text: &str) -> Result<GrubCfg, GrubCfgError> {
    let tokens = tokenize(text)?;
    let mut p = Parser {
        tokens,
        idx: 0,
        out: GrubCfg::default(),
        menu_stack: vec![Vec::new()],
        if_stack: Vec::new(),
    };
    p.parse_block(BlockContext::TopLevel)?;
    p.out.menu = p.menu_stack.pop().unwrap_or_default();
    Ok(p.out)
}

#[derive(Debug, Clone, Copy)]
enum BlockContext {
    TopLevel,
    Submenu,
}

struct Parser {
    tokens: Vec<SpannedToken>,
    idx: usize,
    out: GrubCfg,
    /// The items of each submenu being parsed, innermost last. The bottom
    /// element is the top-level menu.
    menu_stack: Vec<Vec<MenuItem>>,
    /// The `if` blocks being read, innermost last.
    if_stack: Vec<IfFrame>,
}

/// What the parser has seen of one `if` block, to tell whether the file builds
/// its menu from alternatives (entries in two branches) that GRUB would choose
/// between and this parser can't.
struct IfFrame {
    line: usize,
    branches_with_entries: usize,
    current_branch_has_entries: bool,
}

/// Submenus nest through recursive calls, so a file made of nothing but
/// `submenu 'x' {` lines would otherwise overflow the stack and abort the
/// process. Real menus nest two or three deep.
const MAX_SUBMENU_DEPTH: usize = 64;

impl IfFrame {
    fn close_branch(&mut self) {
        if self.current_branch_has_entries {
            self.branches_with_entries += 1;
        }
        self.current_branch_has_entries = false;
    }
}

impl Parser {
    fn peek(&self) -> &Token {
        &self.tokens[self.idx].tok
    }

    fn pos(&self) -> Position {
        self.tokens[self.idx].pos
    }

    fn bump(&mut self) -> &SpannedToken {
        let t = &self.tokens[self.idx];
        if !matches!(t.tok, Token::Eof) {
            self.idx += 1;
        }
        t
    }

    fn skip_seps(&mut self) {
        while matches!(self.peek(), Token::Sep) {
            self.idx += 1;
        }
    }

    fn parse_block(&mut self, ctx: BlockContext) -> Result<(), GrubCfgError> {
        // Submenu stack so flatten can record parent title/id.
        self.parse_block_with_parent(ctx, None, None)
    }

    fn parse_block_with_parent(
        &mut self,
        ctx: BlockContext,
        parent_title: Option<&str>,
        parent_id: Option<&str>,
    ) -> Result<(), GrubCfgError> {
        loop {
            self.skip_seps();
            match self.peek() {
                Token::Eof => {
                    if matches!(ctx, BlockContext::Submenu) {
                        return Err(GrubCfgError::UnexpectedEof {
                            context: "submenu block".into(),
                        });
                    }
                    return Ok(());
                }
                Token::BraceClose => {
                    if matches!(ctx, BlockContext::Submenu) {
                        self.bump();
                        return Ok(());
                    }
                    let pos = self.pos();
                    return Err(GrubCfgError::Unexpected {
                        tok: "}".into(),
                        line: pos.line,
                        col: pos.column,
                        msg: "stray closing brace at top level".into(),
                    });
                }
                _ => {
                    self.parse_statement(parent_title, parent_id)?;
                }
            }
        }
    }

    fn parse_statement(
        &mut self,
        parent_title: Option<&str>,
        parent_id: Option<&str>,
    ) -> Result<(), GrubCfgError> {
        // Read the command keyword (first word of the statement).
        let head_pos = self.pos();
        let head_tok = self.bump().clone();
        let head = match head_tok.tok.as_string_value() {
            Some(s) => s.to_string(),
            None => {
                return Err(GrubCfgError::Unexpected {
                    tok: head_tok.tok.to_string(),
                    line: head_pos.line,
                    col: head_pos.column,
                    msg: "expected command keyword".into(),
                });
            }
        };

        // Outright-rejected directives surface as `Unsupported`.
        if matches!(
            head.as_str(),
            "configfile" | "multiboot" | "multiboot2" | "module" | "module2" | "devicetree"
        ) {
            return Err(GrubCfgError::Unsupported {
                directive: head,
                line: head_pos.line,
                reason: "out of scope for the Proxmox-focused parser".into(),
            });
        }

        match head.as_str() {
            "menuentry" => {
                self.parse_menuentry(
                    head_pos.line,
                    parent_title.map(String::from),
                    parent_id.map(String::from),
                )?;
            }
            "submenu" => {
                self.parse_submenu(head_pos.line)?;
            }
            "set" => {
                self.parse_set_top_level();
            }
            "if" => {
                self.if_stack.push(IfFrame {
                    line: head_pos.line,
                    branches_with_entries: 0,
                    current_branch_has_entries: false,
                });
                self.drain_statement();
            }
            "elif" | "else" => {
                if let Some(frame) = self.if_stack.last_mut() {
                    frame.close_branch();
                }
                if head == "elif" {
                    self.drain_statement();
                }
            }
            "fi" => self.close_if(),
            // These only introduce the statement after them, which can follow
            // on the same line (`then menuentry 'x' { ... }`).
            "then" => {}
            "function" => {
                let start = self.idx;
                self.drain_statement();
                if self.tokens[start..self.idx]
                    .iter()
                    .any(|t| matches!(&t.tok, Token::Word(w) if w == "menuentry" || w == "submenu"))
                {
                    self.note_unsupported(
                        head_pos.line,
                        "`function` defines menu entries; they aren't listed or counted",
                    );
                }
            }
            "source" | "." => {
                let target = self
                    .peek()
                    .as_string_value()
                    .unwrap_or_default()
                    .to_string();
                self.drain_statement();
                // grub-mkconfig writes this hook into every file, and the file
                // it names almost never exists.
                if !target.ends_with("/custom.cfg") {
                    self.note_unsupported(
                        head_pos.line,
                        &format!(
                            "`source` of {target} isn't followed; menu entries it defines aren't listed or counted"
                        ),
                    );
                }
            }
            "blscfg" => {
                self.drain_statement();
                self.note_unsupported(head_pos.line, BLSCFG_NOTE);
            }
            _ => {
                // Skip the rest of this statement - drain args until
                // Sep, BraceOpen, BraceClose, or Eof.
                self.drain_statement();
            }
        }
        Ok(())
    }

    fn note_unsupported(&mut self, line: usize, message: &str) {
        self.out.unsupported.push(UnsupportedConstruct {
            line,
            message: message.to_string(),
        });
    }

    fn close_if(&mut self) {
        let Some(mut frame) = self.if_stack.pop() else {
            return;
        };
        frame.close_branch();
        if frame.branches_with_entries > 1 {
            self.note_unsupported(
                frame.line,
                "`if` has menu entries in more than one branch; GRUB takes one branch and this tool counts every entry",
            );
        }
        if frame.branches_with_entries > 0 {
            self.mark_entry_in_if();
        }
    }

    fn mark_entry_in_if(&mut self) {
        if let Some(frame) = self.if_stack.last_mut() {
            frame.current_branch_has_entries = true;
        }
    }

    /// Drain tokens until a statement terminator, ignoring contents.
    /// Brace-balanced: if we hit an opening brace mid-statement
    /// (e.g. inside an `if [ ... ]; then ... fi` block), we consume
    /// the whole balanced range. This skips function definitions and
    /// `if` constructs we don't care about.
    fn drain_statement(&mut self) {
        loop {
            match self.peek() {
                Token::Sep | Token::Eof | Token::BraceClose => return,
                Token::BraceOpen => {
                    self.bump();
                    self.drain_to_brace_close();
                }
                _ => {
                    self.bump();
                }
            }
        }
    }

    fn drain_to_brace_close(&mut self) {
        let mut depth = 1usize;
        while depth > 0 {
            match self.peek() {
                Token::Eof => return,
                Token::BraceOpen => {
                    depth += 1;
                    self.bump();
                }
                Token::BraceClose => {
                    depth -= 1;
                    self.bump();
                }
                _ => {
                    self.bump();
                }
            }
        }
    }

    /// Parse a top-level `set foo=bar` and stash in variables.
    fn parse_set_top_level(&mut self) {
        // After `set`, the next token should be `name=value` as a single
        // Word (the lexer concatenates `name=` with quoted RHS).
        let arg_tok = self.bump().clone();
        let Some(arg) = arg_tok.tok.as_string_value() else {
            // Some `set` forms have separate name= and value tokens -
            // skip in that case.
            return;
        };
        if let Some(eq) = arg.find('=') {
            let key = arg[..eq].to_string();
            let value = arg[eq + 1..].to_string();
            self.out.variables.insert(key, value);
        }
        // Drain any trailing args on this line just in case.
        self.drain_statement();
    }

    /// Parse a `submenu 'title' [...args] { body }` block. Recurses
    /// into the body so nested menuentries get flattened with their
    /// parent submenu metadata.
    fn parse_submenu(&mut self, line: usize) -> Result<(), GrubCfgError> {
        let (title, id, _classes) = self.read_entry_header("submenu")?;
        self.expect_brace_open("submenu")?;
        // The bottom element of the stack is the top-level menu.
        if self.menu_stack.len() > MAX_SUBMENU_DEPTH {
            return Err(GrubCfgError::Unsupported {
                directive: "submenu".into(),
                line,
                reason: format!("nested more than {MAX_SUBMENU_DEPTH} levels deep"),
            });
        }
        self.mark_entry_in_if();
        self.menu_stack.push(Vec::new());
        let parsed =
            self.parse_block_with_parent(BlockContext::Submenu, Some(&title), id.as_deref());
        let items = self.menu_stack.pop().unwrap_or_default();
        parsed?;
        if let Some(parent) = self.menu_stack.last_mut() {
            parent.push(MenuItem::Submenu(Submenu {
                title,
                id,
                line,
                items,
            }));
        }
        Ok(())
    }

    /// Parse a `menuentry 'title' [args] { body }` block. Reads the
    /// `linux`/`initrd` lines inside.
    fn parse_menuentry(
        &mut self,
        line: usize,
        parent_title: Option<String>,
        parent_id: Option<String>,
    ) -> Result<(), GrubCfgError> {
        let (title, id, classes) = self.read_entry_header("menuentry")?;
        self.expect_brace_open("menuentry")?;
        let mut kernel: Option<String> = None;
        let mut cmdline = String::new();
        let mut initrd: Option<String> = None;

        loop {
            self.skip_seps();
            match self.peek() {
                Token::BraceClose => {
                    self.bump();
                    break;
                }
                Token::Eof => {
                    return Err(GrubCfgError::UnexpectedEof {
                        context: "menuentry block".into(),
                    });
                }
                _ => {
                    let head_tok = self.bump().clone();
                    let head = head_tok.tok.as_string_value().unwrap_or("").to_string();
                    match head.as_str() {
                        "linux" | "linuxefi" => {
                            let args = self.collect_line_args();
                            let mut iter = args.into_iter();
                            if let Some(path) = iter.next() {
                                kernel = Some(path);
                            }
                            let rest: Vec<_> = iter.collect();
                            cmdline = rest.join(" ");
                        }
                        "initrd" | "initrdefi" => {
                            let args = self.collect_line_args();
                            if let Some(path) = args.into_iter().next() {
                                initrd = Some(path);
                            }
                        }
                        _ => {
                            // Drain unknown commands inside menuentry
                            // (load_video, insmod, search, echo, etc.)
                            self.drain_statement();
                        }
                    }
                }
            }
        }

        let kind = if parent_title.is_some() {
            MenuEntryKind::Sub
        } else {
            MenuEntryKind::TopLevel
        };

        self.mark_entry_in_if();
        if let Some(items) = self.menu_stack.last_mut() {
            items.push(MenuItem::Entry(self.out.entries.len()));
        }
        self.out.entries.push(MenuEntry {
            title,
            id,
            classes,
            kernel,
            cmdline,
            initrd,
            kind,
            submenu_title: parent_title,
            submenu_id: parent_id,
            line,
        });
        Ok(())
    }

    /// Collect non-separator tokens until end of line / EOF / brace.
    /// Used to grab linux / initrd args.
    fn collect_line_args(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        loop {
            match self.peek() {
                Token::Sep | Token::Eof | Token::BraceClose | Token::BraceOpen => break,
                Token::Word(_) | Token::SingleQuoted(_) | Token::DoubleQuoted(_) => {
                    let t = self.bump().clone();
                    if let Some(s) = t.tok.as_string_value() {
                        out.push(s.to_string());
                    }
                }
            }
        }
        out
    }

    /// Read the header of a menuentry / submenu line. GRUB takes the first
    /// argument that isn't an option, or an option's value, as the title, so
    /// options may come before it (`menuentry --class foo 'Title'`). The id is
    /// `--id NAME`, `--id=NAME` or `$menuentry_id_option NAME`, and `--class`
    /// values are collected.
    fn read_entry_header(
        &mut self,
        kind: &str,
    ) -> Result<(String, Option<String>, Vec<String>), GrubCfgError> {
        let args = self.collect_line_args();
        let mut title = None;
        let mut classes = Vec::new();
        let mut id = None;
        let mut iter = args.iter();
        while let Some(arg) = iter.next() {
            let (name, inline) = match arg.split_once('=') {
                Some((name, value)) if name.starts_with("--") => (name, Some(value)),
                _ => (arg.as_str(), None),
            };
            match name {
                "--class"
                | "--id"
                | "--users"
                | "--hotkey"
                | "$menuentry_id_option"
                | "${menuentry_id_option}" => {
                    let value = inline.or_else(|| iter.next().map(String::as_str));
                    match (name, value) {
                        ("--class", Some(v)) => classes.push(v.to_string()),
                        ("--users" | "--hotkey", _) | (_, None) => {}
                        (_, Some(v)) => id = Some(v.to_string()),
                    }
                }
                // Flags GRUB knows that take no value, and any other option:
                // none of them changes the answer.
                _ if name.starts_with("--") => {}
                _ if title.is_none() => title = Some(arg.clone()),
                _ => {}
            }
        }

        let Some(title) = title else {
            let pos = self.pos();
            return Err(GrubCfgError::Unexpected {
                tok: "<empty>".into(),
                line: pos.line,
                col: pos.column,
                msg: format!("expected title after `{kind}`"),
            });
        };
        Ok((title, id, classes))
    }

    fn expect_brace_open(&mut self, context: &str) -> Result<(), GrubCfgError> {
        self.skip_seps();
        match self.peek() {
            Token::BraceOpen => {
                self.bump();
                Ok(())
            }
            other => {
                let pos = self.pos();
                Err(GrubCfgError::Unexpected {
                    tok: other.to_string(),
                    line: pos.line,
                    col: pos.column,
                    msg: format!("expected `{{` after `{context}` header"),
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    const PVE2_GRUB_CFG: &str = include_str!("../tests/fixtures/pve2-grub.cfg");

    #[test]
    fn pve2_real_grub_cfg_parses() {
        let cfg = parse_grub_cfg_text(PVE2_GRUB_CFG).expect("parse pve2 grub.cfg");

        // pve2 has multiple top-level entries (the main Proxmox boot,
        // plus memtest86+ variants from 20_memtest86+ and UEFI
        // Firmware Settings from 30_uefi-firmware). The first entry is
        // always the main "Proxmox VE GNU/Linux" simple boot.
        let top = cfg
            .entries
            .iter()
            .filter(|e| e.kind == MenuEntryKind::TopLevel)
            .count();
        let sub = cfg
            .entries
            .iter()
            .filter(|e| e.kind == MenuEntryKind::Sub)
            .count();
        assert!(top >= 1, "expected at least one top-level menuentry");
        assert!(sub >= 2, "expected several submenu entries, got {sub}");
        // Every Sub entry should record the submenu's title.
        for e in cfg.entries.iter().filter(|e| e.kind == MenuEntryKind::Sub) {
            assert!(
                e.submenu_title.is_some(),
                "sub entry {:?} missing submenu_title",
                e.title
            );
        }

        let first = &cfg.entries[0];
        assert_eq!(first.title, "Proxmox VE GNU/Linux");
        assert!(first.id.as_deref().unwrap().starts_with("gnulinux-simple-"));
        assert_eq!(
            first.kernel.as_deref(),
            Some("/boot/vmlinuz-7.0.2-6-pve"),
            "first entry should boot the top kernel"
        );
        assert_eq!(
            first.initrd.as_deref(),
            Some("/boot/initrd.img-7.0.2-6-pve")
        );
        assert!(
            first.cmdline.contains("intel_iommu=on,sp_off iommu=pt"),
            "cmdline preserved: got {:?}",
            first.cmdline
        );
        assert!(first.cmdline.contains("quiet"));
        assert!(first.cmdline.contains("root=/dev/mapper/pve-root"));

        // Recovery entries present + flagged.
        let recovery_count = cfg.entries.iter().filter(|e| e.is_recovery()).count();
        assert!(recovery_count >= 1, "expected at least one recovery entry");

        // Default selector recorded.
        assert!(cfg.variables.contains_key("default") || cfg.variables.contains_key("timeout"));
    }

    #[test]
    fn pve2_kernel_versions_distinct_and_ordered() {
        let cfg = parse_grub_cfg_text(PVE2_GRUB_CFG).unwrap();
        let versions = cfg.kernel_versions();
        assert_ne!(versions.len(), 0);
        // No duplicates.
        let mut sorted = versions.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(
            sorted.len(),
            versions.len(),
            "kernel_versions has duplicates"
        );
    }

    #[test]
    fn rejects_configfile() {
        let text = "configfile /boot/grub/some.cfg\n";
        let err = parse_grub_cfg_text(text).unwrap_err();
        assert!(matches!(err, GrubCfgError::Unsupported { .. }));
    }

    #[test]
    fn submenu_flattening_records_parent_title() {
        let text = "
submenu 'Outer' $menuentry_id_option 'outer-id' {
    menuentry 'Inner' --class linux $menuentry_id_option 'inner-id' {
        linux /vmlinuz-1 root=/dev/sda1
        initrd /initrd-1
    }
}
";
        let cfg = parse_grub_cfg_text(text).unwrap();
        assert_eq!(cfg.entries.len(), 1);
        let e = &cfg.entries[0];
        assert_eq!(e.kind, MenuEntryKind::Sub);
        assert_eq!(e.submenu_title.as_deref(), Some("Outer"));
        assert_eq!(e.submenu_id.as_deref(), Some("outer-id"));
        assert_eq!(e.title, "Inner");
        assert_eq!(e.id.as_deref(), Some("inner-id"));
        assert_eq!(e.kernel.as_deref(), Some("/vmlinuz-1"));
    }

    #[test]
    fn empty_menuentry_no_kernel() {
        let text = "menuentry 'Empty' { }\n";
        let cfg = parse_grub_cfg_text(text).unwrap();
        assert_eq!(cfg.entries.len(), 1);
        assert!(cfg.entries[0].kernel.is_none());
    }

    #[test]
    fn entry_by_id_lookup() {
        let cfg = parse_grub_cfg_text(PVE2_GRUB_CFG).unwrap();
        let first_id = cfg.entries[0].id.clone().unwrap();
        assert!(cfg.entry_by_id(&first_id).is_some());
        assert!(cfg.entry_by_id("nope-no-such-id").is_none());
    }

    #[test]
    fn entry_by_kernel_version_prefers_non_recovery() {
        let cfg = parse_grub_cfg_text(PVE2_GRUB_CFG).unwrap();
        if let Some(v) = cfg.kernel_versions().first() {
            let e = cfg.entry_by_kernel_version(v).unwrap();
            assert!(!e.is_recovery(), "should prefer non-recovery match");
        }
    }
}
