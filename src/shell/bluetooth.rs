//! **Bluetooth devices in range, and pairing with one** (ADR 0029): Windows' own list of them
//! (`DeviceWatcher`), followed only while the Bluetooth page is open - looking costs the radio its time.
//! What is found, what is being paired and the number a device wants compared are readings like any
//! other ([`crate::shell::sysinfo::FrameData`]).

use std::cell::RefCell;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use windows::core::HSTRING;
use windows::Devices::Enumeration::{
    DeviceInformation, DeviceInformationCustomPairing, DeviceInformationKind, DeviceInformationUpdate, DevicePairingKinds, DevicePairingRequestedEventArgs,
    DevicePairingResultStatus, DeviceWatcher,
};
use windows::Foundation::{IPropertyValue, TypedEventHandler};

use crate::shell::sysinfo::{self, BtDevice, Group};

/// A device in range that is not paired.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// What Windows names it by.
    pub id: String,
    pub name: String,
}

/// What a device being paired shows or wants typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub name: String,
    pub pin: String,
    /// The same number has to be on the device, and a person says so; else it is typed there.
    pub confirm: bool,
}

/// One device as Windows lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    pub id: String,
    pub name: String,
    pub paired: bool,
    pub connected: bool,
}

/// The address at the end of `Bluetooth#Bluetooth<radio>-<device>`.
fn address(id: &str) -> u64 {
    id.rsplit('-').next().and_then(|a| u64::from_str_radix(&a.replace(':', ""), 16).ok()).unwrap_or(0)
}

/// What can be paired of `seen`: with a name, and once - a headset speaks both the classic and the low
/// energy Bluetooth, and its sound is in the classic one.
pub fn strangers(seen: &[Seen]) -> Vec<Found> {
    let classic = |s: &Seen| s.id.starts_with("Bluetooth#");
    let twice = |s: &Seen| !classic(s) && seen.iter().any(|o| classic(o) && !o.name.trim().is_empty() && address(&o.id) == address(&s.id));
    seen.iter()
        .filter(|s| !s.name.trim().is_empty() && !twice(s) && !seen.iter().any(|o| o.paired && address(&o.id) == address(&s.id)))
        .map(|s| Found { id: s.id.clone(), name: s.name.trim().into() })
        .collect()
}

/// The paired devices of `seen` that `known` has not: Windows' older list knows no low energy ones.
pub fn with_low_energy(mut known: Vec<BtDevice>, seen: &[Seen]) -> Vec<BtDevice> {
    for s in seen.iter().filter(|s| s.paired && !s.name.trim().is_empty()) {
        match known.iter_mut().find(|d| d.address == address(&s.id)) {
            Some(d) => d.connected |= s.connected,
            None => known.push(BtDevice { name: s.name.trim().into(), connected: s.connected, address: address(&s.id) }),
        }
    }
    known
}

type Devices = Arc<Mutex<Vec<DeviceInformation>>>;

thread_local! {
    /// On the Bluetooth worker alone.
    static WATCHER: RefCell<Option<(DeviceWatcher, Devices)>> = const { RefCell::new(None) };
}

/// Look for devices in range, or stop looking.
pub fn look(on: bool) {
    sysinfo::command(Group::Bluetooth, move || {
        WATCHER.with_borrow_mut(|w| match (on, w.is_some()) {
            (true, false) => *w = watch().ok(),
            (false, true) => {
                if let Some((w, _)) = w.take() {
                    let _ = w.Stop();
                }
                sysinfo::update(|d| d.bt_found.clear());
            }
            _ => {}
        });
    });
}

/// What the watcher has seen so far; on the Bluetooth worker.
pub(crate) fn seen() -> Vec<Seen> {
    WATCHER.with_borrow(|w| w.as_ref().map(|(_, d)| read(&lock(d))).unwrap_or_default())
}

fn read(all: &[DeviceInformation]) -> Vec<Seen> {
    all.iter()
        .map(|d| Seen {
            id: d.Id().map(|h| h.to_string()).unwrap_or_default(),
            name: d.Name().map(|h| h.to_string()).unwrap_or_default(),
            paired: d.Pairing().and_then(|p| p.IsPaired()).unwrap_or(false),
            connected: connected(d).unwrap_or(false),
        })
        .collect()
}

const CONNECTED: &str = "System.Devices.Aep.IsConnected";

fn connected(d: &DeviceInformation) -> windows::core::Result<bool> {
    use windows::core::Interface;
    d.Properties()?.Lookup(&HSTRING::from(CONNECTED))?.cast::<IPropertyValue>()?.GetBoolean()
}

fn watch() -> windows::core::Result<(DeviceWatcher, Devices)> {
    // Both protocols: classic (headsets, older keyboards) and low energy (mice, pens, newer ones).
    let filter = HSTRING::from(
        "System.Devices.Aep.ProtocolId:=\"{e0cbf06c-cd8b-4647-bb8a-263b43f0f974}\" OR System.Devices.Aep.ProtocolId:=\"{bb7bb05e-5972-42b5-94fc-76eaa7084d49}\"",
    );
    let more: windows_collections::IIterable<HSTRING> = vec![HSTRING::from(CONNECTED)].into();
    let w = DeviceInformation::CreateWatcherWithKindAqsFilterAndAdditionalProperties(&filter, &more, DeviceInformationKind::AssociationEndpoint)?;
    let all = Devices::default();
    let tell = |all: &Devices| {
        let found = strangers(&read(&lock(all)));
        sysinfo::update(|d| d.bt_found = found);
    };
    let a = all.clone();
    w.Added(&TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(move |_, d| {
        if let Some(d) = d.as_ref() {
            lock(&a).push(d.clone());
            tell(&a);
        }
        Ok(())
    }))?;
    // An update that is taken into the device's own record, which then says its new name or state.
    let a = all.clone();
    w.Updated(&TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, u| {
        if let Some(u) = u.as_ref() {
            let id = u.Id()?;
            if let Some(d) = lock(&a).iter().find(|d| d.Id().is_ok_and(|i| i == id)) {
                d.Update(u)?;
            }
            tell(&a);
        }
        Ok(())
    }))?;
    let a = all.clone();
    w.Removed(&TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, u| {
        if let Some(u) = u.as_ref() {
            let id = u.Id()?;
            lock(&a).retain(|d| !d.Id().is_ok_and(|i| i == id));
            tell(&a);
        }
        Ok(())
    }))?;
    w.Start()?;
    Ok((w, all))
}

/// Whoever waits for a person's word on the number shown.
static ANSWER: Mutex<Option<Sender<bool>>> = Mutex::new(None);

/// The numbers are the same, or they are not.
pub fn answer(yes: bool) {
    if let Some(tx) = lock(&ANSWER).take() {
        let _ = tx.send(yes);
    }
}

/// **Pairs with a device in range.** One at a time.
pub fn pair(f: Found) {
    if crate::shell::bar_data::frozen() || sysinfo::current().bt_busy.is_some() {
        return;
    }
    sysinfo::update(|d| d.bt_busy = Some(f.name.clone()));
    let _ = std::thread::Builder::new().name("bt-pair".into()).spawn(move || {
        crate::shell::sources::thread_init();
        let status = pair_now(&f);
        *lock(&ANSWER) = None;
        sysinfo::update(|d| (d.bt_busy, d.bt_asks) = (None, None));
        if !matches!(status, Ok(DevicePairingResultStatus::Paired | DevicePairingResultStatus::AlreadyPaired)) {
            crate::shell::frame::tell("bluetooth", &format!("Could not pair with {}", f.name), "Put it in pairing mode and try again.");
        }
        sysinfo::poke();
        crate::shell::bar_data::want_refresh();
    });
}

fn pair_now(f: &Found) -> windows::core::Result<DevicePairingResultStatus> {
    let custom = DeviceInformation::CreateFromIdAsync(&HSTRING::from(f.id.as_str()))?.join()?.Pairing()?.Custom()?;
    let name = f.name.clone();
    let token = custom.PairingRequested(&TypedEventHandler::<DeviceInformationCustomPairing, DevicePairingRequestedEventArgs>::new(move |_, a| {
        a.as_ref().map_or(Ok(()), |a| requested(a, &name))
    }))?;
    let kinds = DevicePairingKinds::ConfirmOnly | DevicePairingKinds::DisplayPin | DevicePairingKinds::ConfirmPinMatch | DevicePairingKinds::ProvidePin;
    let status = custom.PairAsync(kinds).and_then(|op| op.join()).and_then(|r| r.Status());
    let _ = custom.RemovePairingRequested(token);
    status
}

fn requested(a: &DevicePairingRequestedEventArgs, name: &str) -> windows::core::Result<()> {
    let ask = |confirm| -> windows::core::Result<()> {
        let ask = Ask { name: name.into(), pin: a.Pin()?.to_string(), confirm };
        sysinfo::update(|d| d.bt_asks = Some(ask));
        Ok(())
    };
    match a.PairingKind()? {
        DevicePairingKinds::ConfirmPinMatch => {
            let (tx, rx) = channel();
            *lock(&ANSWER) = Some(tx);
            ask(true)?;
            // The device itself gives up at about thirty seconds. No answer is a no.
            let yes = rx.recv_timeout(Duration::from_secs(30)).unwrap_or(false);
            sysinfo::update(|d| d.bt_asks = None);
            if yes { a.Accept() } else { Ok(()) }
        }
        DevicePairingKinds::DisplayPin => {
            ask(false)?;
            a.Accept()
        }
        // A headset from before numbers were compared: it has one of its own, and nearly always this one.
        DevicePairingKinds::ProvidePin => a.AcceptWithPin(&HSTRING::from("0000")),
        _ => a.Accept(),
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(id: &str, name: &str, paired: bool) -> Seen {
        Seen { id: id.into(), name: name.into(), paired, connected: false }
    }

    #[test]
    fn what_can_be_paired_has_a_name_and_is_listed_once() {
        let all = [
            seen("Bluetooth#Bluetooth00:11:22:33:44:55-aa:bb:cc:dd:ee:01", "Headset", false),
            seen("BluetoothLE#BluetoothLE00:11:22:33:44:55-aa:bb:cc:dd:ee:01", "LE-Headset", false),
            seen("BluetoothLE#BluetoothLE00:11:22:33:44:55-aa:bb:cc:dd:ee:02", "Mouse ", false),
            seen("BluetoothLE#BluetoothLE00:11:22:33:44:55-aa:bb:cc:dd:ee:03", "", false),
            seen("Bluetooth#Bluetooth00:11:22:33:44:55-aa:bb:cc:dd:ee:04", "Speaker", true),
            seen("BluetoothLE#BluetoothLE00:11:22:33:44:55-aa:bb:cc:dd:ee:04", "Speaker", false),
        ];
        assert_eq!(strangers(&all).iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["Headset", "Mouse"]);
    }

    #[test]
    fn a_paired_mouse_joins_the_paired_devices() {
        let known = vec![BtDevice { name: "Speaker".into(), connected: false, address: 0xaabb_ccdd_ee04 }];
        let mut all = vec![seen("Bluetooth#Bluetooth00:11:22:33:44:55-aa:bb:cc:dd:ee:04", "Speaker", true), seen("BluetoothLE#BluetoothLE00:11:22:33:44:55-aa:bb:cc:dd:ee:02", "Mouse", true)];
        all[1].connected = true;
        let got = with_low_energy(known, &all);
        assert_eq!(got.iter().map(|d| (d.name.as_str(), d.connected)).collect::<Vec<_>>(), [("Speaker", false), ("Mouse", true)]);
    }
}
