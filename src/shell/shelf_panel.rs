//! **The shelf panel's shell side** (`.scratch/shelf-panel/spec.md`; unified-shell ticket 17):
//! the panel is a drawer of the frame ([`crate::shell::frame::shelf_ui`]), out of the shelf
//! widget's edge and drawn by the frame's painter. This file is what stays of the old window:
//! the seam, and the thumbnails.
//!
//! It draws what the model published (`PlacementIntent::ShelfPanel`) and decides nothing: a
//! press, its moves and its release go back across the seam as [`DomainEvent::Overlay`] named
//! by the card they began on, and the model alone says whether that was a click on a ×, a
//! click on a card, or a card being carried out (ADR 0001, ADR 0006). Likewise a press the
//! mouse hook heard anywhere else is reported as [`ShelfSpot::Outside`]; only the pixels
//! ("is that on the drawer, or on the shelf widget?") are resolved here.

use std::sync::Mutex;

use windows::Win32::Foundation::POINT;
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

use crate::model::bar::{ShelfCard, ShelfGroup, ShelfPanel};
use crate::model::events::{DomainEvent, OverlayEvent, OverlaySurface, PointerPhase, ShelfSpot};
use crate::shell::frame::shelf_ui;
use crate::shell::{bar, overlay};

/// What the panel caught since the last turn, in order, as the pump will say it.
static EVENTS: Mutex<Vec<Caught>> = Mutex::new(Vec::new());

enum Caught {
    /// Phase, spot and the cursor's screen position.
    Pointer(PointerPhase, ShelfSpot, f64, f64),
    /// The selection the panel asked for.
    Select(Vec<u64>),
}

/// The cards whose thumbnail was already asked for (once each; ids are never reused).
static ASKED: Mutex<Vec<u64>> = Mutex::new(Vec::new());

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The path the shell is asked a thumbnail for: files and images only (never a link).
pub fn thumbnail_path(card: &ShelfCard) -> Option<String> {
    (matches!(card.group, ShelfGroup::Files | ShelfGroup::Media) && !card.preview.is_empty()).then(|| card.preview.clone())
}

/// **Pump -> panel.** The model's view, whole: the drawer opens at the shelf widget, follows
/// the view while it stays, and goes down on `None`.
pub fn show_view(view: Option<ShelfPanel>) {
    let open = view.as_ref().map(|v| (v.monitor, v.anchor));
    if let Some(v) = &view {
        request_thumbnails(&[&v.cards, &v.clipboard]);
    }
    shelf_ui::set_view(view);
    crate::shell::frame::shelf_view(open);
}

/// What the panel caught since the last call, as overlay events.
pub fn pump(at_ms: u64) -> Vec<DomainEvent> {
    std::mem::take(&mut *lock(&EVENTS))
        .into_iter()
        .map(|caught| match caught {
            Caught::Pointer(phase, spot, x, y) => DomainEvent::Overlay {
                event: OverlayEvent { surface: OverlaySurface::Shelf(spot), phase, at: (x, y) },
                at_ms,
            },
            Caught::Select(ids) => DomainEvent::ShelfSelect { ids, at_ms },
        })
        .collect()
}

/// Whether a press at this screen point is an outside press: the panel is up and the point
/// is neither on its drawer nor on the shelf widget (whose own click toggles).
pub fn outside(x: f64, y: f64) -> bool {
    let (x, y) = (x as i32, y as i32);
    shelf_ui::is_open() && !crate::shell::frame::over_shelf(x, y) && !bar::over_shelf_count(x, y)
}

pub fn emit(phase: PointerPhase, spot: ShelfSpot) {
    // Where the pointer is now: the model's gesture threshold is measured on the screen.
    let mut at = POINT::default();
    let _ = unsafe { GetCursorPos(&mut at) };
    lock(&EVENTS).push(Caught::Pointer(phase, spot, at.x as f64, at.y as f64));
    overlay::wake();
}

pub fn report(ids: Vec<u64>) {
    lock(&EVENTS).push(Caught::Select(ids));
    overlay::wake();
}

/// The thumbnail workers' queue: the card and its path. Two threads,
/// started on the first ask and living as long as the program: a panel of fifty files is fifty
/// shell extractions, and a thread for each at once is what made opening a full shelf stutter.
static JOBS: std::sync::OnceLock<Mutex<std::sync::mpsc::Sender<(u64, String)>>> = std::sync::OnceLock::new();

/// Ask the shell for the thumbnails the cards still lack, newest card first; the picture fills
/// its card when it lands.
fn request_thumbnails(lists: &[&[ShelfCard]]) {
    let jobs = JOBS.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<(u64, String)>();
        let rx = std::sync::Arc::new(Mutex::new(rx));
        for _ in 0..2 {
            let rx = rx.clone();
            let _ = std::thread::Builder::new().name("shelf-thumb".into()).spawn(move || {
                // The lock is let go of before the work: the other worker takes the next job.
                while let Ok((id, path)) = { let job = lock(&rx).recv(); job } {
                    make_thumbnail(id, path);
                }
            });
        }
        Mutex::new(tx)
    });
    let mut asked = lock(&ASKED);
    // Only the cards that exist are remembered: an id is never reused, so a card that left
    // the shelf would otherwise stay here for the life of the process (audit F-OVR-4).
    asked.retain(|id| lists.iter().any(|cards| cards.iter().any(|c| c.id == *id)));
    for card in lists.iter().flat_map(|cards| cards.iter()) {
        let Some(path) = thumbnail_path(card) else { continue };
        if !asked.contains(&card.id) {
            asked.push(card.id);
            let _ = lock(jobs).send((card.id, path));
        }
    }
}

fn make_thumbnail(id: u64, path: String) {
    // 2x the card's 36 px preview, for a high-DPI monitor (a media tile is 84).
    let Some((w, h, rgba)) = crate::shell::thumbnail::load(&path, 200) else { return };
    shelf_ui::thumb(id, w, h, &rgba);
    crate::shell::frame::repaint_all();
}
