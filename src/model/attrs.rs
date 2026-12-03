//! The window-attribute record the predicates read.
//!
//! This is the whole of what the model knows about a raw window. It is a snapshot,
//! never a cache: the shell rebuilds it on every event and on every rescan, and the
//! predicates are re-run over the fresh record every time (issue 08 - "no" is never
//! cached, which is what catches the splash that became a main window).
//!
//! Style bits travel as raw `u32`s exactly as `GetWindowLongPtrW` returned them, so
//! the shell does no translation and cannot lose a bit on the way.
//!
//! Since issue 20 the record also carries [`Identity`] - the one legalised hook of the
//! v1 spec on this type, one field and no new mechanism. The shell already read all
//! three of its parts on every event and threw them away; now the log line is a
//! derivative of the record instead of a second reader of the desktop.

use crate::model::ids::WindowId;

/// **Identity**: the three things reality knows about a window that are neither its
/// geometry nor its state - its class, its executable and its title (CONTEXT.md,
/// *Window rule*). Reality's to author: a rule reads it and never writes it.
///
/// `None` means *could not be read*, and it is not the same as an empty string. A
/// window with no caption has a title and it is `Some("")`; a window whose class the
/// shell failed to read has no class at all. The difference is load-bearing in exactly
/// one place: a negation tested against a field that could not be read does not match,
/// which is issue 08's rule said again - an unreadable property is a refusal, never a
/// guess.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Identity {
    pub class: Option<String>,
    /// The **full path**, never the file name: two programs of the same name in two
    /// directories are two programs, and the short form is what `exe-ends-with` is for.
    pub exe: Option<String>,
    /// Reality's, and it changes as often as a browser tab - which is why a predicate
    /// property read from it is latched (CONTEXT.md, *Predicate property*).
    pub title: Option<String>,
}

impl std::fmt::Display for Identity {
    /// The shape the session log has always printed. It is written here, once, because
    /// the log line is now a **derivative of identity** rather than a second reader.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let or_unread = |s: &Option<String>| s.clone().unwrap_or_else(|| "?".to_string());
        write!(
            f,
            "class={} exe={} title={:?}",
            or_unread(&self.class),
            or_unread(&self.exe),
            self.title.clone().unwrap_or_default()
        )
    }
}

// Win32 style bits. Plain numbers - the model names no Win32 type.
pub const WS_CHILD: u32 = 0x4000_0000;
pub const WS_CAPTION: u32 = 0x00C0_0000;
pub const WS_THICKFRAME: u32 = 0x0004_0000;
pub const WS_MAXIMIZE: u32 = 0x0100_0000;
pub const WS_MAXIMIZEBOX: u32 = 0x0001_0000;

pub const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
pub const WS_EX_APPWINDOW: u32 = 0x0004_0000;
pub const WS_EX_NOACTIVATE: u32 = 0x0800_0000;
/// The user's own "keep this above everything". Read like any other style bit, and
/// never written: see [`crate::model::floating`].
pub const WS_EX_TOPMOST: u32 = 0x0000_0008;

/// Everything the predicates read about one observed top-level window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowAttrs {
    pub id: WindowId,
    /// False when *any* property below could not be read. Issue 08 (GlazeWM's rule):
    /// an unreadable property is a refusal, never a guess.
    pub readable: bool,
    /// `IsWindow`.
    pub is_window: bool,
    /// `hwnd == GetShellWindow()`.
    pub is_shell_window: bool,
    /// `GWL_STYLE`, verbatim.
    pub style: u32,
    /// `GWL_EXSTYLE`, verbatim.
    pub ex_style: u32,
    /// `GetWindow(hwnd, GW_OWNER) != NULL`.
    pub has_owner: bool,
    /// `IsWindowVisible`.
    pub visible: bool,
    /// `DWMWA_CLOAKED != 0` - any nonzero cloak value counts (issue 08). This also
    /// drops every window of a foreign native desktop for free (issue 14).
    pub cloaked: bool,
    /// The target process runs elevated.
    pub target_elevated: bool,
    /// *We* run elevated. Tier 3 is a relation, not an absolute (issue 08).
    pub self_elevated: bool,
    /// What a **window rule** recognises this window by (issue 20). Nothing in
    /// [`crate::model::predicate`] reads it: the two predicates decide by facts of the
    /// window, and identity is what the *user's* file decides by.
    pub identity: Identity,
}

impl WindowAttrs {
    /// A record with every property unread. The shell fills what it manages to read;
    /// whatever it could not read leaves `readable` false and the predicate refuses.
    pub fn unreadable(id: WindowId) -> Self {
        WindowAttrs {
            id,
            readable: false,
            is_window: false,
            is_shell_window: false,
            style: 0,
            ex_style: 0,
            has_owner: false,
            visible: false,
            cloaked: false,
            target_elevated: false,
            self_elevated: false,
            identity: Identity::default(),
        }
    }

    /// **Open, as a rule's "catches N open windows" counts it**: on screen and uncloaked, and
    /// neither the shell's own window nor a tool window (the taskbar, a floating palette).
    pub fn is_open(&self) -> bool {
        self.readable && self.visible && !self.cloaked && !self.is_shell_window && !self.has_ex_style(WS_EX_TOOLWINDOW)
    }

    pub fn has_style(&self, bits: u32) -> bool {
        self.style & bits != 0
    }

    pub fn has_ex_style(&self, bits: u32) -> bool {
        self.ex_style & bits != 0
    }
}
