//! Acceptance: replay the 512-window dump captured on the development machine and
//! expect exactly what issue `08-managed-window-predicate.md` recorded.
//!
//! This is the test that makes the predicate trustworthy. It drives the model at the
//! seam - attribute records in, verdicts out - and touches no Win32 at all.

use std::collections::BTreeMap;

use niriwin::model::attrs::{
    Identity, WindowAttrs, WS_CAPTION, WS_CHILD, WS_EX_APPWINDOW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_THICKFRAME,
};
use niriwin::model::ids::WindowId;
use niriwin::model::predicate::{placement, select, Placement, RefusalReason};

const DUMP: &str = include_str!("fixtures/08-window-dump.csv");

/// The dump is fully quoted with doubled quotes for escaping, and titles contain
/// commas, quotes and non-ASCII. Twenty lines beat a dependency.
fn split_csv_line(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if in_quotes && chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => fields.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    fields.push(cur);
    fields
}

struct Row {
    exe: String,
    attrs: WindowAttrs,
}

fn load() -> Vec<Row> {
    let text = DUMP.trim_start_matches('\u{feff}');
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let header = split_csv_line(lines.next().expect("header"));
    let col = |name: &str| {
        header
            .iter()
            .position(|h| h == name)
            .unwrap_or_else(|| panic!("column {name} missing from the dump"))
    };
    let (
        c_hwnd,
        c_exe,
        c_visible,
        c_cloaked,
        c_child,
        c_toolwin,
        c_appwin,
        c_noactivate,
        c_caption,
        c_thick,
        c_owner,
        c_procopen,
        c_isshell,
    ) = (
        col("Hwnd"),
        col("Exe"),
        col("Visible"),
        col("Cloaked"),
        col("Child"),
        col("ToolWin"),
        col("AppWin"),
        col("NoActivate"),
        col("Caption"),
        col("ThickFrame"),
        col("Owner"),
        col("ProcOpen"),
        col("IsShell"),
    );

    lines
        .map(|line| {
            let f = split_csv_line(line);
            let flag = |i: usize| f[i] == "True";
            let hwnd = u64::from_str_radix(f[c_hwnd].trim_start_matches("0x"), 16).unwrap();

            let mut style = 0u32;
            if flag(c_child) {
                style |= WS_CHILD;
            }
            if flag(c_caption) {
                style |= WS_CAPTION;
            }
            if flag(c_thick) {
                style |= WS_THICKFRAME;
            }
            let mut ex_style = 0u32;
            if flag(c_toolwin) {
                ex_style |= WS_EX_TOOLWINDOW;
            }
            if flag(c_appwin) {
                ex_style |= WS_EX_APPWINDOW;
            }
            if flag(c_noactivate) {
                ex_style |= WS_EX_NOACTIVATE;
            }

            Row {
                exe: f[c_exe].rsplit('\\').next().unwrap_or("").to_string(),
                attrs: WindowAttrs {
                    id: WindowId(hwnd),
                    // `ProcOpen` was true for all 512: nothing was unreadable.
                    readable: flag(c_procopen),
                    is_window: true,
                    is_shell_window: flag(c_isshell),
                    style,
                    ex_style,
                    has_owner: !f[c_owner].trim().is_empty(),
                    visible: flag(c_visible),
                    cloaked: flag(c_cloaked),
                    // UAC is off on the capture machine, so every process reads as
                    // elevated - including ours. The relation therefore never fires,
                    // which is precisely the point of it being a relation.
                    target_elevated: true,
                    self_elevated: true,
                    identity: Default::default(),
                },
            }
        })
        .collect()
}

#[test]
fn the_captured_dump_yields_exactly_twelve_managed_windows() {
    let rows = load();
    assert_eq!(rows.len(), 512, "the dump is 512 observed windows");

    let mut managed: Vec<(&str, Placement)> = Vec::new();
    let mut histogram: BTreeMap<RefusalReason, usize> = BTreeMap::new();

    for row in &rows {
        match select(&row.attrs) {
            Ok(()) => managed.push((row.exe.as_str(), placement(&row.attrs, None))),
            Err(reason) => *histogram.entry(reason).or_insert(0) += 1,
        }
    }

    let column = managed
        .iter()
        .filter(|(_, p)| *p == Placement::Column)
        .count();
    let floating = managed
        .iter()
        .filter(|(_, p)| *p == Placement::Floating)
        .count();

    assert_eq!(managed.len(), 12, "managed windows: {managed:?}");
    assert_eq!(column, 11, "column windows: {managed:?}");
    assert_eq!(floating, 1, "floating windows: {managed:?}");

    // The exact refusal histogram recorded in issue 08.
    let expected: BTreeMap<RefusalReason, usize> = [
        (RefusalReason::ToolWindow, 169),
        (RefusalReason::OwnedNoCaption, 138),
        (RefusalReason::NotVisible, 99),
        (RefusalReason::ChildWindow, 72),
        (RefusalReason::NoActivate, 20),
        (RefusalReason::ShellWindow, 1),
        (RefusalReason::Cloaked, 1),
    ]
    .into_iter()
    .collect();
    assert_eq!(histogram, expected);
    assert_eq!(histogram.values().sum::<usize>() + managed.len(), 512);
}

#[test]
fn the_managed_windows_are_the_ones_issue_08_named() {
    let rows = load();
    let mut column: Vec<&str> = Vec::new();
    let mut floating: Vec<&str> = Vec::new();
    for row in &rows {
        if select(&row.attrs).is_ok() {
            match placement(&row.attrs, None) {
                Placement::Column => column.push(&row.exe),
                Placement::Floating => floating.push(&row.exe),
            }
        }
    }
    column.sort_unstable();
    let mut expected_column = vec![
        "chat.exe",
        "chat.exe",
        "catsxp.exe",
        "dopus.exe",
        "dopus.exe",
        "dopus.exe",
        "WindowsTerminal.exe",
        "steamwebhelper.exe",
        "steamwebhelper.exe",
        "steamwebhelper.exe",
        "notepad++.exe",
    ];
    expected_column.sort_unstable();
    assert_eq!(column, expected_column);

    // The one floating window is borderless WinForms - no WS_THICKFRAME, no special
    // fullscreen state needed anywhere.
    assert_eq!(floating, vec!["HYDRA.exe"]);
}

#[test]
fn the_refusal_order_is_the_cheap_tiers_first() {
    // Issue 08's histogram only comes out right because `cloaked` fires exactly once:
    // every other cloaked window is refused earlier and more cheaply. If the tiers
    // were reordered this count would move, so it pins the order.
    let rows = load();
    let cloaked_total = rows.iter().filter(|r| r.attrs.cloaked).count();
    let refused_as_cloaked = rows
        .iter()
        .filter(|r| select(&r.attrs) == Err(RefusalReason::Cloaked))
        .count();
    assert_eq!(cloaked_total, 15);
    assert_eq!(refused_as_cloaked, 1);
}

#[test]
fn no_size_reaches_the_predicate_and_identity_reaches_neither_of_the_two() {
    // This test used to say that no class, title or size could reach the predicate at
    // all. Issue 20 turned half of that over on purpose: the record now carries
    // **identity**, because a window rule the user wrote has to recognise a window
    // somehow. The other half stands and the type is still its guarantee - there is
    // nowhere to put a *size*, and a minimized window stays `WS_VISIBLE` at ~146x24, so
    // any size filter would throw it away.
    //
    // What replaces the half that fell is not a shape but a rule these two functions
    // keep: **`select` and `placement` never read `identity`**. They decide by facts of
    // the window; the user's file decides by identity, and it does so outside them
    // (`model::rules`). So the assertion is that giving a window a name changes neither
    // verdict.
    let a = WindowAttrs::unreadable(WindowId(1));
    let WindowAttrs {
        id: _,
        readable: _,
        is_window: _,
        is_shell_window: _,
        style: _,
        ex_style: _,
        has_owner: _,
        visible: _,
        cloaked: _,
        target_elevated: _,
        self_elevated: _,
        // The one field the two predicates may not read. There is still no `width`, no
        // `height` and no `rect`, and this fails to compile if one is ever added.
        identity: _,
    } = a;

    let mut named = WindowAttrs {
        id: WindowId(2),
        readable: true,
        is_window: true,
        is_shell_window: false,
        style: WS_THICKFRAME | WS_CAPTION,
        ex_style: 0,
        has_owner: false,
        visible: true,
        cloaked: false,
        target_elevated: false,
        self_elevated: false,
        identity: Default::default(),
    };
    let anonymous = placement(&named, None);
    assert_eq!(select(&named), Ok(()));
    named.identity = Identity {
        class: Some("Chrome_WidgetWin_1".to_string()),
        exe: Some(r"C:\Program Files\chrome.exe".to_string()),
        title: Some("Inbox - Gmail".to_string()),
    };
    assert_eq!(select(&named), Ok(()), "a name is not a reason to refuse");
    assert_eq!(
        placement(&named, None),
        anonymous,
        "and it is not a reason to float either"
    );
}
