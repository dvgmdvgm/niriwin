//! **The vocabulary of motion**: one predicate, one rule, two constants - the whole of
//! how the program decides that something on screen moves.
//!
//! [`spec.md` §8](../../.scratch/niriwin-look/spec.md) states the rule this file is:
//!
//! > **The mirror rule.** Motion that mirrors the desktop takes the settings of the
//! > movement that caused it. Motion belonging to a control takes a language constant.
//!
//! The mirrors are the bar, the tab strip, the focus ring, the overview and the curtain:
//! they display someone else's geometry, and a person who chose "Springy" is entitled to
//! see a spring on them too. A control - a configurator switch, card or rail - mirrors
//! nothing and moves identically under any settings, which is [`Rider::Control`]'s whole
//! reason to carry no config at all.
//!
//! **Ticket `look/17` moved this out of the curtain**, which is its only tenant so far:
//! before this file existed, `curtain.rs` held its own copy of the three movements'
//! knobs and its own accessibility read, and every one of that module's own functions
//! (`knobs`, `animates`, `tuning`, `system_animations_on`) is exactly what lives here now,
//! unchanged in behaviour - the curtain's motion is not touched by the move, only its
//! address is. Tickets `20` and `21` are the next tenants: the bar's five movements and
//! the tab strip's ride on the same stand-in mechanism both ask this file the same
//! question the curtain already does, and neither may grow a second copy of the answer.
//!
//! **The one accessibility predicate** - [`reduced`] - is consulted by both riders: a
//! mirror through its own switch *and* this bit, a control through this bit alone,
//! because a control has no switch of its own to be off with. This is also the whole of
//! how the "No motion" preset silences the language constants without a key of its own:
//! setting every movement's switch off is a fact this predicate already reads, so a
//! fourth key that says the same thing again is never written.

use std::sync::Mutex;

use windows::core::BOOL;
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

use crate::model::config::{Animation, Animations};
use crate::model::intents::Motion;
use crate::model::ease::{self, Tween};
use crate::model::spring;

/// **The three movements' knobs**, as config left them (ticket 36), and the one place
/// that holds them. Stored rather than carried through the seam for the reason the
/// overlay module's accent is: this is the shell's business entirely, and the model does
/// not branch on any of it.
static ANIMATIONS: Mutex<Animations> = Mutex::new(Animations::shipped());

/// `[animations] scale` (0 = off), the one duration scale of every timed motion.
static ANIM_SCALE: Mutex<f64> = Mutex::new(1.0);

pub fn set_anim_scale(scale: f64) {
    *ANIM_SCALE.lock().unwrap_or_else(|e| e.into_inner()) = scale.max(0.0);
}

pub fn anim_scale() -> f64 {
    *ANIM_SCALE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Called from `shell::config_io` at startup, and by the configurator when a knob is
/// applied live.
pub fn set_animations(a: &Animations) {
    set_anim_scale(a.scale);
    if let Ok(mut slot) = ANIMATIONS.lock() {
        *slot = *a;
    }
}

fn snapshot() -> Animations {
    match ANIMATIONS.lock() {
        Ok(a) => *a,
        Err(e) => *e.into_inner(),
    }
}

fn knobs(motion: Motion) -> Animation {
    let a = snapshot();
    match motion {
        Motion::Strip => a.strip,
        Motion::Workspace { .. } => a.workspace,
        Motion::Overview => a.overview,
    }
}

/// **The one accessibility predicate, in the one place it lives**: the system said no,
/// or every movement is switched off. Everything this spec makes subject to
/// accessibility - a mirror's own switch already covers "this one movement is off";
/// this is what covers the system setting and the case a control has no switch to read.
///
/// A read that fails is taken as "yes, animations are on": this program's own default is
/// to animate, and a failed read must not be a way of turning the desktop still.
/// **How a control obeys it**: exactly as a reconfiguration obeys the same fact for a
/// mirror - checked before a retarget, and answered with [`crate::model::spring::Spring::snap`]
/// rather than a [`tuning`] this predicate would otherwise have to smuggle a giant
/// stiffness into. `tuning`'s numbers stay real spring constants for exactly this reason:
/// an "instant" spring is not a spring with an extreme stiffness, which the fixed-step
/// integrator cannot promise to stay stable under - it is no spring at all.
pub fn reduced() -> bool {
    let a = snapshot();
    let all_off = !a.strip.enabled && !a.workspace.enabled && !a.overview.enabled;
    all_off || anim_scale() <= 0.0 || (a.respect_system && !system_animations_on())
}

fn system_animations_on() -> bool {
    let mut on = BOOL::from(true);
    unsafe {
        let ok = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut on as *mut BOOL as *mut core::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        ok.is_err() || on.as_bool()
    }
}

/// **Does this movement animate right now?** Two answers folded into one, because the
/// second is defined out of the first: the movement's own switch, and - when the user
/// asked for it - the system's "show animations" accessibility setting.
///
/// Read once at the moment a mirror would start moving - one `SystemParametersInfo` per
/// episode and not one hook anywhere. A change of the system setting arrives through the
/// settings-change resync that is already in the program, because the next episode reads
/// the switch afresh and there is nothing cached to invalidate.
pub fn animates(motion: Motion) -> bool {
    knobs(motion).enabled && !reduced()
}

/// **The two language constants a control rides**, fixed and tuned by eye during the
/// build (`look/17`). Neither takes a knob - the precedent is the pill's radius.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    /// Hover, pressed and a glyph lighting up. Seeded at roughly 70 ms.
    Fast,
    /// A moving selection, an expanding card, scrolling, a switch's knob, the keyboard
    /// focus ring. Seeded at roughly 210 ms.
    Ordinary,
}

/// Stiffness and damping ratio for [`Language::Fast`], stated directly rather than
/// through [`spring::tuning`]'s user-facing knob: a language constant is not a value a
/// person typed, so there is no `speed` to square.
const FAST: (f32, f32) = (5_100.0, 1.0);

/// Stiffness and damping ratio for [`Language::Ordinary`].
const ORDINARY: (f32, f32) = (570.0, 1.0);

/// **What caused the motion**: the movement that mirrors the desktop, or the language
/// constant a control always rides. [`tuning`] is the one function the mirror rule is -
/// there is no per-surface copy of the choice between these two, only a per-surface
/// choice of *which* [`Rider`] applies to a given update.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rider {
    /// A mirror: it takes the settings of the movement that caused it. The caller must
    /// already have confirmed [`animates`] - this is the "how", not the "whether".
    Mirror(Motion),
    /// A control: it takes a language constant, regardless of the user's settings.
    Control(Language),
}

/// **The mirror rule, whole.** A mirror asks the movement that caused it; a control asks
/// a constant. One function, so no surface writes its own copy of the decision.
pub fn tuning(rider: Rider) -> (f32, f32) {
    match rider {
        Rider::Mirror(motion) => {
            let k = knobs(motion);
            spring::tuning(k.speed as f32, k.bounce as f32)
        }
        Rider::Control(Language::Fast) => FAST,
        Rider::Control(Language::Ordinary) => ORDINARY,
    }
}

/// **The mirror rule on `ease` curves**: how long and along which curve a tween rides,
/// scaled by `anim-scale`. A mirror takes its movement's speed (and a curve that overshoots
/// when it bounces); a control takes a language constant.
pub fn curve(rider: Rider) -> ease::Motion {
    let m = match rider {
        Rider::Mirror(motion) => {
            let k = knobs(motion);
            let curve = if k.bounce > 0.0 { ease::DEFAULT_SPATIAL } else { ease::STANDARD };
            ease::Motion { ms: 300.0 / k.speed.max(0.1), curve }
        }
        Rider::Control(Language::Fast) => ease::Motion { ms: 100.0, curve: ease::FAST_EFFECTS },
        Rider::Control(Language::Ordinary) => ease::M_DEFAULT_EFFECTS,
    };
    m.scaled(anim_scale())
}

/// A tween retargeted under [`curve`]; the accessibility predicate gets the final word,
/// answered with a snap.
pub fn glide<const N: usize>(tween: &mut Tween<N>, target: [f32; N], rider: Rider) {
    if reduced() {
        tween.snap(target);
    } else {
        tween.retarget(target, curve(rider));
    }
}

/// **The mirror rule, felt at a single spring.** A control or a mirror already confirmed
/// to [`animates`] retargets under [`tuning`]; the accessibility predicate still gets the
/// final word, answered with [`spring::Spring::snap`].
pub fn drive<const N: usize>(spring: &mut spring::Spring<N>, target: [f32; N], rider: Rider) {
    if reduced() {
        spring.snap(target);
    } else {
        spring.retarget(target, tuning(rider));
    }
}
