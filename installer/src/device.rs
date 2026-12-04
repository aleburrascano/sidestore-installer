use std::time::{Duration, Instant};

use idevice::{
    IdeviceError, IdeviceService,
    lockdown::LockdownClient,
    provider::IdeviceProvider,
    usbmuxd::{Connection, UsbmuxdAddr, UsbmuxdDevice},
};

use crate::{
    config::{DEVICE_LABEL, PAIR_RETRY_EVERY},
    error::{Failure, Result},
};

pub fn usbmuxd_help() -> &'static str {
    if cfg!(target_os = "windows") {
        "Install iTunes or the Apple Devices app from the Microsoft Store (they include Apple's USB driver), plug the iPhone in, and rerun"
    } else if cfg!(target_os = "macos") {
        "Plug the iPhone in with a data cable and rerun"
    } else {
        "Install and start it: sudo apt install usbmuxd && sudo systemctl start usbmuxd (or plug the phone in again), then rerun"
    }
}

pub async fn list(addr: &UsbmuxdAddr) -> Result<Vec<UsbmuxdDevice>> {
    let unreachable = |e: IdeviceError| {
        Failure::new(format!("cannot talk to usbmuxd, the service that sees USB iPhones ({e}). {}", usbmuxd_help()))
    };
    let mut connection = addr.connect(0).await.map_err(unreachable)?;
    connection.get_devices().await.map_err(unreachable)
}

pub fn pick_one(devices: Vec<UsbmuxdDevice>) -> Result<UsbmuxdDevice> {
    let (usb, other): (Vec<UsbmuxdDevice>, Vec<UsbmuxdDevice>) =
        devices.into_iter().partition(|d| d.connection_type == Connection::Usb);
    let mut unique: Vec<UsbmuxdDevice> = Vec::new();
    for device in usb {
        if !unique.iter().any(|d| d.udid == device.udid) {
            unique.push(device);
        }
    }
    match unique.len() {
        0 if other.is_empty() => Err(Failure::new("no iPhone found over USB. Plug it in, unlock it, and use a data cable")),
        0 => Err(Failure::new(
            "an iPhone is visible only over Wi-Fi, not USB. Plug it in with a data cable, unlock it, and rerun",
        )),
        1 => Ok(unique.remove(0)),
        n => {
            let udids: Vec<&str> = unique.iter().map(|d| d.udid.as_str()).collect();
            Err(Failure::new(format!(
                "{n} iPhones are plugged in by USB ({}). Leave only the one to onboard plugged in, then rerun",
                udids.join(", ")
            )))
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum PairAttempt {
    WaitForTrust,
    Denied,
    Fatal,
}

pub fn classify_pair_error(error: &IdeviceError) -> PairAttempt {
    match error {
        IdeviceError::PairingDialogResponsePending | IdeviceError::PasswordProtected | IdeviceError::DeviceLocked => PairAttempt::WaitForTrust,
        IdeviceError::UserDeniedPairing => PairAttempt::Denied,
        _ => PairAttempt::Fatal,
    }
}

pub struct Paired {
    pub already: bool,
}

async fn existing_record_works(addr: &UsbmuxdAddr, provider: &dyn IdeviceProvider, udid: &str) -> bool {
    let Ok(mut connection) = addr.connect(0).await else {
        return false;
    };
    let Ok(record) = connection.get_pair_record(udid).await else {
        return false;
    };
    let Ok(mut lockdown) = LockdownClient::connect(provider).await else {
        return false;
    };
    lockdown.start_session(&record).await.is_ok()
}

async fn pair_until_answered(provider: &dyn IdeviceProvider, buid: &str) -> std::result::Result<Vec<u8>, IdeviceError> {
    let mut lockdown = LockdownClient::connect(provider).await?;
    let host_id = uuid::Uuid::new_v4().to_string().to_uppercase();
    lockdown.pair(host_id, buid, None).await?.serialize()
}

pub async fn ensure_paired(addr: &UsbmuxdAddr, device: &UsbmuxdDevice, timeout: Duration) -> Result<Paired> {
    let provider = device.to_provider(addr.clone(), DEVICE_LABEL);
    if existing_record_works(addr, &provider, &device.udid).await {
        return Ok(Paired { already: true });
    }
    println!("On the iPhone: unlock it, tap Trust, and enter the passcode. Waiting up to {} seconds.", timeout.as_secs());
    let unreachable = |e: IdeviceError| Failure::new(format!("cannot talk to usbmuxd ({e}). {}", usbmuxd_help()));
    let buid = addr.connect(0).await.map_err(unreachable)?.get_buid().await.map_err(unreachable)?;
    let timed_out = || {
        Failure::new(format!(
            "the iPhone was not paired after {} seconds. Unlock it, tap Trust, enter the passcode, then rerun",
            timeout.as_secs()
        ))
    };
    let started = Instant::now();
    let mut said_locked = false;
    loop {
        let remaining = timeout.saturating_sub(started.elapsed());
        if remaining.is_zero() {
            return Err(timed_out());
        }
        let outcome = match tokio::time::timeout(remaining, pair_until_answered(&provider, &buid)).await {
            Ok(outcome) => outcome,
            Err(_) => return Err(timed_out()),
        };
        match outcome {
            Ok(record) => {
                addr.connect(0)
                    .await
                    .map_err(unreachable)?
                    .save_pair_record(&device.udid, record)
                    .await
                    .map_err(|e| Failure::new(format!("the iPhone accepted the pairing but usbmuxd could not save it ({e}). Rerun this installer")))?;
                return Ok(Paired { already: false });
            }
            Err(error) => match classify_pair_error(&error) {
                PairAttempt::WaitForTrust => {
                    if !said_locked {
                        println!("The iPhone is locked. Unlock it; the installer keeps trying.");
                        said_locked = true;
                    }
                    tokio::time::sleep(PAIR_RETRY_EVERY).await;
                }
                PairAttempt::Denied => {
                    return Err(Failure::new(
                        "Trust was declined on the iPhone. Rerun, and tap Trust when the iPhone asks (if it never asks: Settings, General, Transfer or Reset iPhone, Reset, Reset Location & Privacy)",
                    ));
                }
                PairAttempt::Fatal => {
                    return Err(Failure::new(format!("pairing with the iPhone failed ({error}). Unplug and replug it, unlock it, then rerun")));
                }
            },
        }
    }
}

pub async fn describe(provider: &dyn IdeviceProvider, addr: &UsbmuxdAddr, udid: &str) -> String {
    let named = async {
        let record = addr.connect(0).await.ok()?.get_pair_record(udid).await.ok()?;
        let mut lockdown = LockdownClient::connect(provider).await.ok()?;
        lockdown.start_session(&record).await.ok()?;
        let name = lockdown.get_value(Some("DeviceName"), None).await.ok()?;
        let version = lockdown.get_value(Some("ProductVersion"), None).await.ok()?;
        Some(format!("{}, iOS {}", name.as_string()?, version.as_string()?))
    };
    match named.await {
        Some(text) => format!("{text}, UDID {udid}"),
        None => format!("iPhone, UDID {udid}"),
    }
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr};

    use super::*;

    fn device(udid: &str, connection_type: Connection, device_id: u32) -> UsbmuxdDevice {
        UsbmuxdDevice {
            connection_type,
            udid: udid.to_string(),
            device_id,
        }
    }

    #[test]
    fn no_device_says_plug_it_in() {
        let err = pick_one(vec![]).unwrap_err().to_string();
        assert!(err.starts_with("no iPhone found"), "{err}");
        assert!(err.contains("Plug it in"));
    }

    #[test]
    fn one_device_is_picked() {
        let picked = pick_one(vec![device("A", Connection::Usb, 1)]).unwrap();
        assert_eq!(picked.udid, "A");
    }

    #[test]
    fn two_devices_are_refused_and_listed() {
        let err = pick_one(vec![device("A", Connection::Usb, 1), device("B", Connection::Usb, 2)])
            .unwrap_err()
            .to_string();
        assert!(err.contains("2 iPhones are plugged in") && err.contains('A') && err.contains('B'), "{err}");
    }

    #[test]
    fn a_wifi_only_phone_is_refused_with_a_say_to_plug_it_in() {
        let wifi = Connection::Network(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 5)));
        let err = pick_one(vec![device("A", wifi, 7)]).unwrap_err().to_string();
        assert!(err.contains("only over Wi-Fi") && err.contains("USB"), "{err}");
    }

    #[test]
    fn a_phone_seen_over_wifi_and_usb_counts_once_as_the_usb_one() {
        let wifi = Connection::Network(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 5)));
        let picked = pick_one(vec![device("A", wifi, 7), device("A", Connection::Usb, 1)]).unwrap();
        assert_eq!(picked.connection_type, Connection::Usb);
        assert_eq!(picked.device_id, 1);
    }

    #[test]
    fn a_second_phone_that_is_only_on_wifi_does_not_make_the_choice_ambiguous() {
        let wifi = Connection::Network(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 9)));
        let picked = pick_one(vec![device("A", Connection::Usb, 1), device("B", wifi, 8)]).unwrap();
        assert_eq!(picked.udid, "A");
    }

    #[test]
    fn pairing_errors_are_sorted_into_wait_denied_and_fatal() {
        assert_eq!(classify_pair_error(&IdeviceError::PairingDialogResponsePending), PairAttempt::WaitForTrust);
        assert_eq!(classify_pair_error(&IdeviceError::PasswordProtected), PairAttempt::WaitForTrust);
        assert_eq!(classify_pair_error(&IdeviceError::UserDeniedPairing), PairAttempt::Denied);
        assert_eq!(classify_pair_error(&IdeviceError::DeviceNotFound), PairAttempt::Fatal);
    }
}
