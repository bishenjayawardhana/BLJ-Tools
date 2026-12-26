//! Quick Share discovery and dispatch: Windows Nearby Share, Bluetooth (`fsquirt.exe`),
//! Google Quick Share (`QuickShare.exe`), and Phone Link handoff.
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use windows::core::*;
use windows::ApplicationModel::DataTransfer::*;
use windows::Devices::Bluetooth::BluetoothDevice;
use windows::Devices::Enumeration::DeviceInformation;
use windows::Foundation::TypedEventHandler;
use windows::Storage::{IStorageItem, StorageFile};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use windows::Win32::UI::Shell::IDataTransferManagerInterop;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShareKind {
    WindowsNearby,
    GoogleQuickShare,
    Bluetooth,
    PhoneLink,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShareTarget {
    pub kind: ShareKind,
    pub name: String,
    pub detail: String,
    pub connected: bool,
    pub available: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShareTargets {
    pub windows_nearby: bool,
    pub google_quick_share: Option<PathBuf>,
    pub phone_link: Option<crate::phone::PhoneCompanion>,
    pub bluetooth: Vec<ShareTarget>,
    pub targets: Vec<ShareTarget>,
}

/// Filter and deduplicate file paths, keeping only existing regular files.
pub fn validate_files<P: AsRef<Path>>(paths: &[P]) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for p in paths {
        let pb = p.as_ref().to_path_buf();
        if pb.is_file() && seen.insert(pb.to_string_lossy().to_lowercase()) {
            out.push(pb);
        }
    }
    out
}

fn quick_share_candidates_from(local_app_data: Option<&Path>, program_files: Option<&Path>, program_files_x86: Option<&Path>) -> Vec<PathBuf> {
    let mut out = Vec::with_capacity(6);
    if let Some(local) = local_app_data {
        out.push(local.join("Programs").join("Google").join("Quick Share").join("QuickShare.exe"));
        out.push(local.join("Google").join("Quick Share").join("QuickShare.exe"));
        out.push(local.join("Google").join("NearbyShare").join("QuickShare.exe"));
    }
    if let Some(pf) = program_files {
        out.push(pf.join("Google").join("Quick Share").join("QuickShare.exe"));
        out.push(pf.join("Google").join("Nearby Share").join("QuickShare.exe"));
    }
    if let Some(pf86) = program_files_x86 {
        out.push(pf86.join("Google").join("Quick Share").join("QuickShare.exe"));
    }
    out
}

/// Locate Google Quick Share (`QuickShare.exe`) via registry App Paths or standard install directories.
pub fn find_google_quick_share() -> Option<PathBuf> {
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        for sub in [
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\QuickShare.exe",
            r"SOFTWARE\Google\Quick Share",
            r"SOFTWARE\Google\Nearby Share",
        ] {
            for val in ["", "InstallLocation", "Path"] {
                if let Some(raw) = crate::util::reg_text(root, sub, val) {
                    let trimmed = raw.trim().trim_matches('"');
                    if trimmed.is_empty() {
                        continue;
                    }
                    let p = PathBuf::from(trimmed);
                    if p.is_file() {
                        return Some(p);
                    }
                    let exe = p.join("QuickShare.exe");
                    if exe.is_file() {
                        return Some(exe);
                    }
                }
            }
        }
    }
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let pf = std::env::var_os("ProgramFiles").map(PathBuf::from);
    let pf86 = std::env::var_os("ProgramFiles(x86)").map(PathBuf::from);
    quick_share_candidates_from(local.as_deref(), pf.as_deref(), pf86.as_deref())
        .into_iter()
        .find(|p| p.is_file())
}

/// Check whether Windows Share / Nearby Share is supported on this machine.
pub fn windows_nearby_supported() -> bool {
    DataTransferManager::IsSupported().unwrap_or(false)
}

fn paired_bluetooth_targets() -> Vec<ShareTarget> {
    const CONNECTED: &HSTRING = h!("System.Devices.Aep.IsConnected");
    let Ok(selector) = BluetoothDevice::GetDeviceSelectorFromPairingState(true) else {
        return Vec::new();
    };
    let props: windows_collections::IIterable<HSTRING> = vec![CONNECTED.clone()].into();
    let Ok(all) = DeviceInformation::FindAllAsyncAqsFilterAndAdditionalProperties(&selector, &props).and_then(|op| op.join()) else {
        return Vec::new();
    };
    let mut out: Vec<ShareTarget> = all
        .into_iter()
        .filter_map(|d| {
            let name = d.Name().ok()?.to_string();
            if name.is_empty() {
                return None;
            }
            let connected = d
                .Properties()
                .ok()?
                .Lookup(CONNECTED)
                .ok()
                .and_then(|v| v.cast::<windows::Foundation::IReference<bool>>().ok()?.Value().ok())
                .unwrap_or(false);
            Some(ShareTarget {
                kind: ShareKind::Bluetooth,
                name,
                detail: if connected { "Connected".into() } else { "Paired".into() },
                connected,
                available: true,
            })
        })
        .collect();
    out.sort_by_key(|t| (!t.connected, t.name.to_lowercase()));
    out.dedup_by(|a, b| a.name.eq_ignore_ascii_case(&b.name));
    out
}

/// Discover all available share targets (Windows Nearby Share, Google Quick Share, Phone Link, paired Bluetooth).
pub fn discover_targets() -> ShareTargets {
    let windows_nearby = windows_nearby_supported();
    let google_quick_share = find_google_quick_share();
    let phone_link = crate::phone::read();
    let bluetooth = paired_bluetooth_targets();

    let mut targets = Vec::new();
    if windows_nearby {
        targets.push(ShareTarget {
            kind: ShareKind::WindowsNearby,
            name: "Windows Nearby Share".into(),
            detail: "System share picker".into(),
            connected: true,
            available: true,
        });
    }
    if google_quick_share.is_some() {
        targets.push(ShareTarget {
            kind: ShareKind::GoogleQuickShare,
            name: "Google Quick Share".into(),
            detail: "Android & Chromebook".into(),
            connected: true,
            available: true,
        });
    }
    if let Some(p) = &phone_link {
        targets.push(ShareTarget {
            kind: ShareKind::PhoneLink,
            name: p.name.clone(),
            detail: if p.connected { "Phone Link connected".into() } else { "Phone Link".into() },
            connected: p.connected,
            available: true,
        });
    }
    targets.extend(bluetooth.iter().cloned());

    ShareTargets { windows_nearby, google_quick_share, phone_link, bluetooth, targets }
}

fn data_requested_token() -> &'static Mutex<Option<(isize, i64)>> {
    static TOKEN: OnceLock<Mutex<Option<(isize, i64)>>> = OnceLock::new();
    TOKEN.get_or_init(|| Mutex::new(None))
}

/// Open the native Windows Share / Nearby Share picker for `hwnd`, pre-populated with `files`.
/// Must be called on the window's UI/STA thread (where `hwnd` was created).
pub fn share_windows_nearby(hwnd: isize, files: &[PathBuf]) -> Result<()> {
    let valid = validate_files(files);
    if valid.is_empty() {
        return Err(Error::from(windows::Win32::Foundation::E_INVALIDARG));
    }
    let hw = crate::util::hwnd(hwnd);
    unsafe {
        let interop: IDataTransferManagerInterop = windows::core::factory::<DataTransferManager, IDataTransferManagerInterop>()?;
        let dtm: DataTransferManager = interop.GetForWindow(hw)?;

        if let Ok(mut slot) = data_requested_token().lock() {
            if let Some((prev_hwnd, prev_tok)) = slot.take() {
                if prev_hwnd == hwnd {
                    let _ = dtm.RemoveDataRequested(prev_tok);
                }
            }
        }

        let payload = valid.clone();
        let token = dtm.DataRequested(&TypedEventHandler::<DataTransferManager, DataRequestedEventArgs>::new(move |_, args| {
            let Some(args) = args.as_ref() else { return Ok(()) };
            let req = args.Request()?;
            let deferral = req.GetDeferral()?;
            let data = req.Data()?;
            let props = data.Properties()?;
            props.SetTitle(&HSTRING::from("Quick Share"))?;
            props.SetDescription(&HSTRING::from(format!("Sharing {} file(s)", payload.len())))?;

            let mut items: Vec<Option<IStorageItem>> = Vec::with_capacity(payload.len());
            for path in &payload {
                if let Ok(op) = StorageFile::GetFileFromPathAsync(&HSTRING::from(path.as_os_str())) {
                    if let Ok(sf) = op.join() {
                        if let Ok(item) = sf.cast::<IStorageItem>() {
                            items.push(Some(item));
                        }
                    }
                }
            }
            if !items.is_empty() {
                let iter: windows_collections::IIterable<IStorageItem> = items.into();
                data.SetStorageItems(&iter, true)?;
            } else {
                req.FailWithDisplayText(&HSTRING::from("No readable files to share"))?;
            }
            let _ = deferral.Complete();
            Ok(())
        }))?;

        if let Ok(mut slot) = data_requested_token().lock() {
            *slot = Some((hwnd, token));
        }
        interop.ShowShareUIForWindow(hw)
    }
}

/// Launch the Windows Bluetooth File Transfer wizard (`fsquirt.exe -send`).
pub fn share_bluetooth(files: &[PathBuf]) -> std::io::Result<()> {
    let valid = validate_files(files);
    let mut cmd = Command::new("fsquirt.exe");
    cmd.arg("-send");
    for f in valid {
        cmd.arg(f);
    }
    cmd.spawn().map(|_| ())
}

/// Launch Google Quick Share (`QuickShare.exe`) with the queued files.
pub fn share_google_quick_share(files: &[PathBuf]) -> std::io::Result<()> {
    let exe = find_google_quick_share().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "QuickShare.exe not found"))?;
    let valid = validate_files(files);
    let mut cmd = Command::new(exe);
    for f in valid {
        cmd.arg(f);
    }
    cmd.spawn().map(|_| ())
}

/// Resolve Phone Link's file-transfer URI when paired.
pub fn phone_link_transfer_uri(phone: Option<&crate::phone::PhoneCompanion>) -> String {
    if let Some(p) = phone {
        if let Some((_, url)) = p.features.iter().find(|(label, u)| label.eq_ignore_ascii_case("send files") || u.contains("filetransfer")) {
            return url.clone();
        }
    }
    "ms-phone:filetransfer".to_string()
}

/// Hand off to Phone Link (and optionally Windows Share UI when files are queued and `hwnd != 0`).
pub fn share_phone_link(hwnd: isize, files: &[PathBuf]) -> Result<()> {
    let phone = crate::phone::read();
    let uri = phone_link_transfer_uri(phone.as_ref());
    if !files.is_empty() && hwnd != 0 && windows_nearby_supported() {
        return share_windows_nearby(hwnd, files);
    }
    crate::util::open(&uri);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_files_keeps_existing_files_only() {
        let dir = std::env::temp_dir().join(format!("blj-share-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let f1 = dir.join("sample.txt");
        std::fs::write(&f1, b"hello").unwrap();
        let missing = dir.join("missing.txt");

        let out = validate_files(&[dir.clone(), f1.clone(), f1.clone(), missing]);
        assert_eq!(out, vec![f1.clone()]);

        let _ = std::fs::remove_file(f1);
        let _ = std::fs::remove_dir(dir);
    }

    #[test]
    fn quick_share_candidate_discovery_finds_standard_path() {
        let base = std::env::temp_dir().join(format!("blj-qs-test-{}", std::process::id()));
        let exe = base.join("Programs").join("Google").join("Quick Share").join("QuickShare.exe");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, b"").unwrap();

        let candidates = quick_share_candidates_from(Some(&base), None, None);
        assert!(candidates.into_iter().any(|p| p == exe && p.is_file()));

        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn phone_link_uri_prefers_companion_feature() {
        let p = crate::phone::PhoneCompanion {
            name: "Pixel".into(),
            connected: true,
            bluetooth: true,
            battery: "85%".into(),
            screen_url: "ms-phone:".into(),
            features: vec![("Send files".into(), "ms-phone:filetransfer?id=1".into())],
            recent: vec![],
        };
        assert_eq!(phone_link_transfer_uri(Some(&p)), "ms-phone:filetransfer?id=1");
        assert_eq!(phone_link_transfer_uri(None), "ms-phone:filetransfer");
    }
}
