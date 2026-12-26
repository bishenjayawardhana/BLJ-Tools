//! BLJ Tools — Windows 11 Native XAML Visual Tree TAP (`blj_xaml_tap.dll`).
//! Loaded into `explorer.exe` via Microsoft's official `InitializeXamlDiagnosticsEx` API.
//! Provides zero-flicker, zero-crash native XAML manipulation on `explorer.exe`'s UI thread:
//!   1. True 100% Clear / Acrylic / Blur / Opaque Taskbar (`Rectangle#BackgroundFill` + `Shell_TrayWnd` alpha-zero subclass)
//!   2. Taskbar 1px Top Border show/hide (`Rectangle#BackgroundStroke`) & Auto-Hide 0px tucked protection
//!   3. Rounded System Tray Overflow (`^`) styling (`Border#OverflowFlyoutBackgroundBorder`) — zero outer rectangular frame!
//!   4. Three-Finger Swipe Up (`Win + Tab` Task View) Virtual Desktops Bottom Bar Clear/Glass (`VirtualDesktopBarBackground` / `VirtualDesktopSwitcherBackground`)
//!   5. Smooth 60fps Taskbar Icon Hover Float-Up & Magnify Spring Animation (`Taskbar.TaskListButton` / `ExperienceToggleButton`)
//!   6. Automatic 100% restore to stock Windows 11 appearance if `blj-toolbox.exe` closes or exits!

#![allow(non_snake_case, non_camel_case_types, clippy::missing_safety_doc)]

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};

// ============================================================================
// Shared Memory IPC Contract (`Local\BLJ_Tools_XamlTapState_v1`)
// ============================================================================

pub const SHM_MAGIC: u32 = 0x424C_4A58; // "BLJX"
pub const SHM_VERSION: u32 = 1;
pub const WM_BLJ_TAP_SYNC: u32 = 0x8000 + 0x42; // WM_APP + 0x42

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XamlTapSharedState {
    pub magic: u32,
    pub version: u32,
    pub seq: u32,
    pub owner_pid: u32,

    // Taskbar appearance (active resolved scenario)
    pub tb_enabled: u8,
    pub tb_mode: u8, // 0=Normal, 1=Clear, 2=Blur, 3=Acrylic, 4=Opaque/Solid
    pub tb_show_border: u8,
    pub tb_autohide_tucked: u8,
    pub tb_color_argb: u32, // 0xAARRGGBB

    // System Tray Overflow (^) rounded inner XAML border
    pub tray_overflow_enabled: u8,
    pub tray_overflow_mode: u8,
    pub _pad0: [u8; 2],
    pub tray_overflow_argb: u32,

    // Three-Finger Up (Win+Tab Task View) Virtual Desktops Bottom Bar
    pub taskview_bar_enabled: u8,
    pub taskview_bar_mode: u8,
    pub _pad1: [u8; 2],
    pub taskview_bar_argb: u32,

    // Native Taskbar Icon Hover Float-Up / Magnify Animation
    pub hover_enabled: u8,
    pub hover_mode: u8, // 0=Float Up, 1=Float + Magnify, 2=Dock Wave (Neighbors Lift)
    pub _pad2: [u8; 2],
    pub hover_lift_px: f32,
    pub hover_scale: f32,
    pub hover_speed: f32,

    // Unload / clean restore command
    pub restore_and_detach: u8,
    pub _pad3: [u8; 3],

    // Live telemetry written by TAP back to BLJ Tools
    pub tap_attached: u32,
    pub tracked_taskbars: u32,
    pub tracked_overflows: u32,
    pub tracked_taskview_bars: u32,
    pub tracked_buttons: u32,
}

// ============================================================================
// Minimal Raw Win32 / COM / WinRT FFI (Zero heavy dependencies -> ~90 KB DLL)
// ============================================================================

type HRESULT = i32;
type ULONG = u32;
type DWORD = u32;
type UINT = u32;
type BOOL = i32;
type HWND = isize;
type HDC = isize;
type HBRUSH = isize;
type HINSTANCE = isize;
type HANDLE = isize;
type WPARAM = usize;
type LPARAM = isize;
type LRESULT = isize;
type BSTR = *mut u16;
type PCWSTR = *const u16;
type HSTRING = isize;
type InstanceHandle = u64;

const S_OK: HRESULT = 0;
const S_FALSE: HRESULT = 1;
const E_NOINTERFACE: HRESULT = 0x8000_4002u32 as i32;
const E_POINTER: HRESULT = 0x8000_4003u32 as i32;
const CLASS_E_NOAGGREGATION: HRESULT = 0x8004_0110u32 as i32;
const CLASS_E_CLASSNOTAVAILABLE: HRESULT = 0x8004_0111u32 as i32;

const FILE_MAP_ALL_ACCESS: DWORD = 0x000F_001F;
const PROCESS_QUERY_LIMITED_INFORMATION: DWORD = 0x1000;
const STILL_ACTIVE: DWORD = 259;
const HWND_MESSAGE: HWND = -3;
const WM_TIMER: UINT = 0x0113;
const WM_PAINT: UINT = 0x000F;
const WM_NCDESTROY: UINT = 0x0082;
const BLACK_BRUSH: i32 = 4;
const DCX_WINDOW: DWORD = 0x0000_0001;
const DCX_CACHE: DWORD = 0x0000_0002;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct GUID {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct POINT {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct RECT {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[repr(C)]
pub struct WNDCLASSW {
    pub style: UINT,
    pub lpfnWndProc: Option<unsafe extern "system" fn(HWND, UINT, WPARAM, LPARAM) -> LRESULT>,
    pub cbClsExtra: i32,
    pub cbWndExtra: i32,
    pub hInstance: HINSTANCE,
    pub hIcon: isize,
    pub hCursor: isize,
    pub hbrBackground: HBRUSH,
    pub lpszMenuName: PCWSTR,
    pub lpszClassName: PCWSTR,
}

pub const CLSID_BLJ_XAML_TAP: GUID = GUID {
    data1: 0xd7a4_e2c1,
    data2: 0x8b59,
    data3: 0x4e3f,
    data4: [0x9a, 0x12, 0x6c, 0x4f, 0x08, 0xe5, 0xb9, 0x21],
};
const IID_IUNKNOWN: GUID = GUID {
    data1: 0x0000_0000,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};
const IID_ICLASSFACTORY: GUID = GUID {
    data1: 0x0000_0001,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};
const IID_IOBJECTWITHSITE: GUID = GUID {
    data1: 0xfc48_01a3,
    data2: 0x2ba9,
    data3: 0x11cf,
    data4: [0xa2, 0x29, 0x00, 0xaa, 0x00, 0x3d, 0x73, 0x52],
};
const IID_IXAMLDIAGNOSTICS: GUID = GUID {
    data1: 0x18c9_e2b6,
    data2: 0x3f43,
    data3: 0x4116,
    data4: [0x9f, 0x2b, 0xff, 0x93, 0x5d, 0x77, 0x70, 0xd2],
};
const IID_IVISUALTREESERVICE: GUID = GUID {
    data1: 0xa593_b11a,
    data2: 0xd17f,
    data3: 0x48bb,
    data4: [0x8f, 0x66, 0x83, 0x91, 0x07, 0x31, 0xc8, 0xa5],
};
const IID_IVISUALTREESERVICE2: GUID = GUID {
    data1: 0x130f_5136,
    data2: 0xec43,
    data3: 0x4f61,
    data4: [0x89, 0xc7, 0x98, 0x01, 0xa3, 0x6d, 0x2e, 0x95],
};
const IID_IVISUALTREESERVICE3: GUID = GUID {
    data1: 0x0e79_c6e0,
    data2: 0x85a0,
    data3: 0x4be8,
    data4: [0xb4, 0x1a, 0x65, 0x5c, 0xf1, 0xfd, 0x19, 0xbd],
};
const IID_IVISUALTREESERVICECALLBACK: GUID = GUID {
    data1: 0xaa7a_8931,
    data2: 0x80e4,
    data3: 0x4fec,
    data4: [0x8f, 0x3b, 0x55, 0x3f, 0x87, 0xb4, 0x96, 0x6e],
};
const IID_IVISUALTREESERVICECALLBACK2: GUID = GUID {
    data1: 0xbad9_eb88,
    data2: 0xae77,
    data3: 0x4397,
    data4: [0xb9, 0x48, 0x5f, 0xa2, 0xdb, 0x0a, 0x19, 0xea],
};
const IID_IXAMLREADERSTATICS: GUID = GUID {
    data1: 0x9891_c6bd,
    data2: 0x534f,
    data3: 0x4955,
    data4: [0xb8, 0x5a, 0x8a, 0x8d, 0xc0, 0xdc, 0xa6, 0x02],
};

type SubclassProc =
    unsafe extern "system" fn(HWND, UINT, WPARAM, LPARAM, usize, usize) -> LRESULT;

#[link(name = "kernel32")]
extern "system" {
    fn OpenFileMappingW(dwDesiredAccess: DWORD, bInheritHandle: BOOL, lpName: PCWSTR) -> HANDLE;
    fn MapViewOfFile(
        hFileMappingObject: HANDLE,
        dwDesiredAccess: DWORD,
        dwFileOffsetHigh: DWORD,
        dwFileOffsetLow: DWORD,
        dwNumberOfBytesToMap: usize,
    ) -> *mut c_void;
    fn CloseHandle(hObject: HANDLE) -> BOOL;
    fn GetModuleHandleW(lpModuleName: PCWSTR) -> HINSTANCE;
    fn LoadLibraryW(lpLibFileName: PCWSTR) -> HINSTANCE;
    fn GetProcAddress(hModule: HINSTANCE, lpProcName: *const u8) -> *const c_void;
    fn OpenProcess(dwDesiredAccess: DWORD, bInheritHandle: BOOL, dwProcessId: DWORD) -> HANDLE;
    fn GetExitCodeProcess(hProcess: HANDLE, lpExitCode: *mut DWORD) -> BOOL;
}

#[link(name = "user32")]
extern "system" {
    fn RegisterClassW(lpWndClass: *const WNDCLASSW) -> u16;
    fn CreateWindowExW(
        dwExStyle: DWORD,
        lpClassName: PCWSTR,
        lpWindowName: PCWSTR,
        dwStyle: DWORD,
        X: i32,
        Y: i32,
        nWidth: i32,
        nHeight: i32,
        hWndParent: HWND,
        hMenu: isize,
        hInstance: HINSTANCE,
        lpParam: *const c_void,
    ) -> HWND;
    fn DefWindowProcW(hWnd: HWND, Msg: UINT, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
    fn SetTimer(hWnd: HWND, nIDEvent: usize, uElapse: UINT, lpTimerFunc: *const c_void) -> usize;
    fn FindWindowW(lpClassName: PCWSTR, lpWindowName: PCWSTR) -> HWND;
    fn FindWindowExW(hParent: HWND, hChildAfter: HWND, lpszClass: PCWSTR, lpszWindow: PCWSTR) -> HWND;
    fn GetClientRect(hWnd: HWND, lpRect: *mut RECT) -> BOOL;
    fn GetWindowRect(hWnd: HWND, lpRect: *mut RECT) -> BOOL;
    fn GetCursorPos(lpPoint: *mut POINT) -> BOOL;
    fn GetDCEx(hWnd: HWND, hrgnClip: isize, flags: DWORD) -> HDC;
    fn ReleaseDC(hWnd: HWND, hDC: HDC) -> i32;
    fn FillRect(hDC: HDC, lprc: *const RECT, hbr: HBRUSH) -> i32;
    fn InvalidateRect(hWnd: HWND, lpRect: *const RECT, bErase: BOOL) -> BOOL;
}

#[link(name = "gdi32")]
extern "system" {
    fn GetStockObject(i: i32) -> HBRUSH;
}

#[link(name = "comctl32")]
extern "system" {
    fn SetWindowSubclass(
        hWnd: HWND,
        pfnSubclass: SubclassProc,
        uIdSubclass: usize,
        dwRefData: usize,
    ) -> BOOL;
    fn RemoveWindowSubclass(hWnd: HWND, pfnSubclass: SubclassProc, uIdSubclass: usize) -> BOOL;
    fn DefSubclassProc(hWnd: HWND, uMsg: UINT, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
}

#[link(name = "oleaut32")]
extern "system" {
    fn SysAllocStringLen(strIn: *const u16, ui: UINT) -> BSTR;
    fn SysFreeString(bstrString: BSTR);
    fn SysStringLen(pbstr: BSTR) -> UINT;
}

#[link(name = "ole32")]
extern "system" {
    fn CoTaskMemFree(pv: *mut c_void);
}

type WindowsCreateStringFn = unsafe extern "system" fn(PCWSTR, u32, *mut HSTRING) -> HRESULT;
type WindowsDeleteStringFn = unsafe extern "system" fn(HSTRING) -> HRESULT;
type RoGetActivationFactoryFn =
    unsafe extern "system" fn(HSTRING, *const GUID, *mut *mut c_void) -> HRESULT;

unsafe fn combase_fns() -> Option<(
    WindowsCreateStringFn,
    WindowsDeleteStringFn,
    RoGetActivationFactoryFn,
)> {
    let cb_w = wide_null("combase.dll");
    let mut h = GetModuleHandleW(cb_w.as_ptr());
    if h == 0 {
        h = LoadLibraryW(cb_w.as_ptr());
    }
    if h == 0 {
        return None;
    }
    let p_create = GetProcAddress(h, b"WindowsCreateString\0".as_ptr());
    let p_delete = GetProcAddress(h, b"WindowsDeleteString\0".as_ptr());
    let p_ro = GetProcAddress(h, b"RoGetActivationFactory\0".as_ptr());
    if p_create.is_null() || p_delete.is_null() || p_ro.is_null() {
        return None;
    }
    Some((
        std::mem::transmute(p_create),
        std::mem::transmute(p_delete),
        std::mem::transmute(p_ro),
    ))
}

// ============================================================================
// `<xamlom.h>` Exact COM Structs & VTables
// ============================================================================

#[repr(C)]
pub struct SourceInfo {
    pub FileName: BSTR,
    pub LineNumber: u32,
    pub ColumnNumber: u32,
    pub CharPosition: u32,
    pub Hash: BSTR,
}

#[repr(C)]
pub struct ParentChildRelation {
    pub Parent: InstanceHandle,
    pub Child: InstanceHandle,
    pub ChildIndex: u32,
}

#[repr(C)]
pub struct VisualElement {
    pub Handle: InstanceHandle,
    pub SrcInfo: SourceInfo,
    pub Type: BSTR,
    pub Name: BSTR,
    pub NumChildren: u32,
}

#[repr(C)]
pub struct IUnknownVtbl {
    pub QueryInterface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    pub AddRef: unsafe extern "system" fn(*mut c_void) -> ULONG,
    pub Release: unsafe extern "system" fn(*mut c_void) -> ULONG,
}

#[repr(C)]
pub struct IUnknownRaw {
    pub lpVtbl: *const IUnknownVtbl,
}

#[repr(C)]
pub struct IXamlReaderStaticsVtbl {
    pub base: IUnknownVtbl,
    pub GetIids: *const c_void,
    pub GetRuntimeClassName: *const c_void,
    pub GetTrustLevel: *const c_void,
    pub Load: unsafe extern "system" fn(*mut c_void, HSTRING, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct IXamlReaderStaticsRaw {
    pub lpVtbl: *const IXamlReaderStaticsVtbl,
}

#[repr(C)]
pub struct IXamlDiagnosticsVtbl {
    pub base: IUnknownVtbl,
    pub GetDispatcher: *const c_void,
    pub GetUiLayer: *const c_void,
    pub GetApplication: *const c_void,
    pub GetIInspectableFromHandle:
        unsafe extern "system" fn(*mut c_void, InstanceHandle, *mut *mut c_void) -> HRESULT,
    pub GetHandleFromIInspectable:
        unsafe extern "system" fn(*mut c_void, *mut c_void, *mut InstanceHandle) -> HRESULT,
    pub HitTest:
        unsafe extern "system" fn(*mut c_void, RECT, *mut u32, *mut *mut InstanceHandle) -> HRESULT,
    pub RegisterInstance:
        unsafe extern "system" fn(*mut c_void, *mut c_void, *mut InstanceHandle) -> HRESULT,
    pub GetInitializationData: *const c_void,
}

#[repr(C)]
pub struct IXamlDiagnosticsRaw {
    pub lpVtbl: *const IXamlDiagnosticsVtbl,
}

#[repr(C)]
pub struct IVisualTreeService2Vtbl {
    pub base: IUnknownVtbl,
    pub AdviseVisualTreeChange: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
    pub UnadviseVisualTreeChange: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
    pub GetEnums: *const c_void,
    pub CreateInstance:
        unsafe extern "system" fn(*mut c_void, BSTR, BSTR, *mut InstanceHandle) -> HRESULT,
    pub GetPropertyValuesChain: *const c_void,
    pub SetProperty:
        unsafe extern "system" fn(*mut c_void, InstanceHandle, InstanceHandle, u32) -> HRESULT,
    pub ClearProperty: unsafe extern "system" fn(*mut c_void, InstanceHandle, u32) -> HRESULT,
    pub GetCollectionCount: *const c_void,
    pub GetCollectionElements: *const c_void,
    pub AddChild: *const c_void,
    pub RemoveChild: *const c_void,
    pub ClearChildren: *const c_void,
    pub GetPropertyIndex:
        unsafe extern "system" fn(*mut c_void, InstanceHandle, PCWSTR, *mut u32) -> HRESULT,
    pub GetProperty:
        unsafe extern "system" fn(*mut c_void, InstanceHandle, u32, *mut InstanceHandle) -> HRESULT,
    pub ReplaceResource: *const c_void,
    pub RenderTargetBitmap: *const c_void,
}

#[repr(C)]
pub struct IVisualTreeService2Raw {
    pub lpVtbl: *const IVisualTreeService2Vtbl,
}

// ============================================================================
// String / BSTR / XamlReader Helpers
// ============================================================================

fn tap_log(_line: &str) {}

fn wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn bstr_to_string(b: BSTR) -> String {
    if b.is_null() {
        return String::new();
    }
    let len = SysStringLen(b) as usize;
    if len == 0 {
        return String::new();
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(b, len))
}

struct OwnedBstr(BSTR);
impl OwnedBstr {
    unsafe fn new(s: &str) -> Self {
        let u: Vec<u16> = s.encode_utf16().collect();
        Self(SysAllocStringLen(u.as_ptr(), u.len() as u32))
    }
}
impl Drop for OwnedBstr {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { SysFreeString(self.0) };
        }
    }
}

unsafe fn xaml_load_and_register(diag: *mut IXamlDiagnosticsRaw, xaml: &str) -> Option<InstanceHandle> {
    if diag.is_null() {
        return None;
    }
    let (win_create_str, win_del_str, ro_get_fac) = combase_fns()?;
    let cls = wide_null("Windows.UI.Xaml.Markup.XamlReader");
    let mut h_cls: HSTRING = 0;
    if win_create_str(cls.as_ptr(), (cls.len() - 1) as u32, &mut h_cls) != S_OK {
        return None;
    }
    let mut fac_ptr: *mut c_void = null_mut();
    let hr_fac = ro_get_fac(h_cls, &IID_IXAMLREADERSTATICS, &mut fac_ptr);
    let _ = win_del_str(h_cls);
    if hr_fac != S_OK || fac_ptr.is_null() {
        return None;
    }
    let fac = fac_ptr as *mut IXamlReaderStaticsRaw;

    let xw = wide_null(xaml);
    let mut h_xaml: HSTRING = 0;
    let mut obj_ptr: *mut c_void = null_mut();
    if win_create_str(xw.as_ptr(), (xw.len() - 1) as u32, &mut h_xaml) == S_OK {
        let _ = ((*(*fac).lpVtbl).Load)(fac_ptr, h_xaml, &mut obj_ptr);
        let _ = win_del_str(h_xaml);
    }
    let _ = ((*(*fac).lpVtbl).base.Release)(fac_ptr);

    if obj_ptr.is_null() {
        return None;
    }
    let mut handle: InstanceHandle = 0;
    let hr_reg = ((*(*diag).lpVtbl).RegisterInstance)(diag as *mut c_void, obj_ptr, &mut handle);
    let unk = obj_ptr as *mut IUnknownRaw;
    let _ = ((*(*unk).lpVtbl).Release)(obj_ptr);
    if hr_reg == S_OK && handle != 0 {
        Some(handle)
    } else {
        None
    }
}

unsafe fn build_brush_handle(
    diag: *mut IXamlDiagnosticsRaw,
    mode: u8,
    argb: u32,
) -> Option<InstanceHandle> {
    let a = ((argb >> 24) & 0xFF) as u8;
    let r = ((argb >> 16) & 0xFF) as u8;
    let g = ((argb >> 8) & 0xFF) as u8;
    let b = (argb & 0xFF) as u8;

    let xaml = match mode {
        // 1 = Clear (100% transparent, 0 opacity), 2 = Blur (DWM blur beneath, XAML clear)
        1 | 2 => {
            "<SolidColorBrush xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" Color=\"#00000000\" Opacity=\"0\"/>".to_string()
        }
        // 3 = Native Win11 Fluent AcrylicBrush (Backdrop source stays frosted even when unfocused!)
        3 => {
            let op = (a as f32 / 255.0).clamp(0.04, 0.96);
            format!(
                "<AcrylicBrush xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" BackgroundSource=\"Backdrop\" TintColor=\"#{r:02X}{g:02X}{b:02X}\" TintOpacity=\"{op:.3}\" FallbackColor=\"#{r:02X}{g:02X}{b:02X}\"/>"
            )
        }
        // 4 = Solid / Tinted Clear (#AARRGGBB)
        _ => {
            let eff_a = if a == 0 { 0xCC } else { a };
            format!(
                "<SolidColorBrush xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" Color=\"#{eff_a:02X}{r:02X}{g:02X}{b:02X}\"/>"
            )
        }
    };
    xaml_load_and_register(diag, &xaml)
}

// ============================================================================
// UI-Thread Engine State (Strictly Accessed Only on explorer.exe's XAML UI Thread!)
// ============================================================================

struct SavedProp {
    idx: u32,
    orig: InstanceHandle,
    overridden: bool,
}

struct StyledElement {
    props: HashMap<&'static str, SavedProp>,
}

struct ButtonSpring {
    tf_handle: InstanceHandle,
    ty_idx: u32,
    sx_idx: u32,
    sy_idx: u32,
    orig_rt_idx: u32,
    orig_rt_val: InstanceHandle,
    attached: bool,
    cur_lift: f32,
    vel_lift: f32,
    cur_scale: f32,
    vel_scale: f32,
}

struct UiThreadEngine {
    diag: *mut IXamlDiagnosticsRaw,
    vts2: *mut IVisualTreeService2Raw,
    _msg_hwnd: HWND,
    shm_handle: HANDLE,
    shm_ptr: *mut XamlTapSharedState,
    last_seq: u32,
    restored_clean: bool,

    parents: HashMap<InstanceHandle, InstanceHandle>,
    names: HashMap<InstanceHandle, String>,
    types: HashMap<InstanceHandle, String>,

    taskbar_fills: HashMap<InstanceHandle, StyledElement>,
    taskbar_strokes: HashMap<InstanceHandle, StyledElement>,
    overflow_borders: HashMap<InstanceHandle, StyledElement>,
    taskview_bars: HashMap<InstanceHandle, StyledElement>,
    buttons: HashMap<InstanceHandle, ButtonSpring>,
    subclassed_taskbars: HashSet<HWND>,
}

static SUBCLASS_BLACK_ACTIVE: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static ENGINE: std::cell::RefCell<Option<UiThreadEngine>> = const { std::cell::RefCell::new(None) };
}

unsafe extern "system" fn taskbar_black_subclass_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _ref_data: usize,
) -> LRESULT {
    if msg == WM_PAINT && SUBCLASS_BLACK_ACTIVE.load(Ordering::Relaxed) != 0 {
        let mut rc = RECT::default();
        if GetClientRect(hwnd, &mut rc) != 0 {
            let dc = GetDCEx(hwnd, 0, DCX_WINDOW | DCX_CACHE);
            if dc != 0 {
                let brush = GetStockObject(BLACK_BRUSH);
                let _ = FillRect(dc, &rc, brush);
                let _ = ReleaseDC(hwnd, dc);
            }
        }
        return 0;
    }
    if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(hwnd, taskbar_black_subclass_proc, 0x424C_4A01);
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

impl UiThreadEngine {
    unsafe fn ensure_init(diag: *mut IXamlDiagnosticsRaw, vts2: *mut IVisualTreeService2Raw) {
        ENGINE.with(|cell| {
            if cell.borrow().is_some() {
                return;
            }
            if diag.is_null() || vts2.is_null() {
                return;
            }

            // Register message-only window on this exact XAML UI thread
            let cls_name = wide_null("BLJ_XamlTapMsgWnd");
            let hinst = GetModuleHandleW(null());
            let wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(tap_msg_wndproc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: 0,
                hCursor: 0,
                hbrBackground: 0,
                lpszMenuName: null(),
                lpszClassName: cls_name.as_ptr(),
            };
            let _ = RegisterClassW(&wc);
            let msg_hwnd = CreateWindowExW(
                0,
                cls_name.as_ptr(),
                cls_name.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                0,
                hinst,
                null(),
            );
            if msg_hwnd != 0 {
                let _ = SetTimer(msg_hwnd, 1, 16, null());
            }
            tap_log(&format!("ensure_init on XAML UI thread: msg_hwnd=0x{msg_hwnd:X}"));

            let mut eng = UiThreadEngine {
                diag,
                vts2,
                _msg_hwnd: msg_hwnd,
                shm_handle: 0,
                shm_ptr: null_mut(),
                last_seq: u32::MAX,
                restored_clean: false,
                parents: HashMap::with_capacity(512),
                names: HashMap::with_capacity(512),
                types: HashMap::with_capacity(512),
                taskbar_fills: HashMap::new(),
                taskbar_strokes: HashMap::new(),
                overflow_borders: HashMap::new(),
                taskview_bars: HashMap::new(),
                buttons: HashMap::new(),
                subclassed_taskbars: HashSet::new(),
            };
            eng.try_connect_shm();
            *cell.borrow_mut() = Some(eng);
        });
    }

    unsafe fn try_connect_shm(&mut self) -> bool {
        if !self.shm_ptr.is_null() {
            return true;
        }
        let shm_name = wide_null("Local\\BLJ_Tools_XamlTapState_v1");
        let h = OpenFileMappingW(FILE_MAP_ALL_ACCESS, 0, shm_name.as_ptr());
        if h == 0 {
            return false;
        }
        let ptr = MapViewOfFile(h, FILE_MAP_ALL_ACCESS, 0, 0, size_of::<XamlTapSharedState>())
            as *mut XamlTapSharedState;
        if ptr.is_null() {
            let _ = CloseHandle(h);
            return false;
        }
        self.shm_handle = h;
        self.shm_ptr = ptr;
        (*ptr).tap_attached = 1;
        true
    }

    fn has_ancestor_matching(&self, start: InstanceHandle, needle: &str) -> bool {
        let mut cur = start;
        for _ in 0..24 {
            if let Some(t) = self.types.get(&cur) {
                if t.contains(needle) {
                    return true;
                }
            }
            if let Some(n) = self.names.get(&cur) {
                if n.contains(needle) {
                    return true;
                }
            }
            match self.parents.get(&cur) {
                Some(&p) if p != 0 && p != cur => cur = p,
                _ => break,
            }
        }
        false
    }

    unsafe fn on_tree_add(&mut self, rel: &ParentChildRelation, elem: &VisualElement) {
        let ty = bstr_to_string(elem.Type);
        let nm = bstr_to_string(elem.Name);
        if rel.Parent != 0 {
            self.parents.insert(elem.Handle, rel.Parent);
        }
        if !nm.is_empty() {
            self.names.insert(elem.Handle, nm.clone());
        }
        if !ty.is_empty() {
            self.types.insert(elem.Handle, ty.clone());
        }

        let mut matched_new = false;

        // 1. Taskbar BackgroundFill & 1px Top Border BackgroundStroke
        if ty == "Windows.UI.Xaml.Shapes.Rectangle"
            && (nm == "BackgroundFill" || nm == "BackgroundStroke")
            && (rel.Parent == 0 || self.has_ancestor_matching(rel.Parent, "Taskbar"))
        {
            if nm == "BackgroundFill" {
                self.taskbar_fills
                    .entry(elem.Handle)
                    .or_insert_with(|| StyledElement {
                        props: HashMap::new(),
                    });
            } else {
                self.taskbar_strokes
                    .entry(elem.Handle)
                    .or_insert_with(|| StyledElement {
                        props: HashMap::new(),
                    });
            }
            matched_new = true;
        }
        // 2. System Tray Overflow (^) Rounded Inner Border
        else if nm == "OverflowFlyoutBackgroundBorder" {
            self.overflow_borders
                .entry(elem.Handle)
                .or_insert_with(|| StyledElement {
                    props: HashMap::new(),
                });
            matched_new = true;
        }
        // 3. Three-Finger Up (Win+Tab Task View) Virtual Desktops Bottom Bar & 3-Finger Left/Right Switcher
        else if nm == "VirtualDesktopBarBackground"
            || nm == "VirtualDesktopSwitcherBackground"
            || nm == "TaskSwitcherBackground"
            || nm == "AltTabBackground"
            || ((nm == "BackgroundBorder" || nm == "BackgroundFill")
                && (rel.Parent != 0
                    && (self.has_ancestor_matching(rel.Parent, "VirtualDesktop")
                        || self.has_ancestor_matching(rel.Parent, "TaskSwitcher")
                        || self.has_ancestor_matching(rel.Parent, "AltTab"))))
        {
            self.taskview_bars
                .entry(elem.Handle)
                .or_insert_with(|| StyledElement {
                    props: HashMap::new(),
                });
            matched_new = true;
        }
        // 4. Native Taskbar App & System Buttons (for smooth float-up hover animation)
        else if ty == "Taskbar.TaskListButton" || ty == "Taskbar.ExperienceToggleButton" {
            self.buttons.entry(elem.Handle).or_insert(ButtonSpring {
                tf_handle: 0,
                ty_idx: u32::MAX,
                sx_idx: u32::MAX,
                sy_idx: u32::MAX,
                orig_rt_idx: u32::MAX,
                orig_rt_val: 0,
                attached: false,
                cur_lift: 0.0,
                vel_lift: 0.0,
                cur_scale: 1.0,
                vel_scale: 0.0,
            });
            matched_new = true;
        }

        if matched_new {
            tap_log(&format!(
                "matched XAML element: type='{ty}' name='{nm}' handle=0x{:X} (fills={} strokes={} ov={} tv={} btns={})",
                elem.Handle,
                self.taskbar_fills.len(),
                self.taskbar_strokes.len(),
                self.overflow_borders.len(),
                self.taskview_bars.len(),
                self.buttons.len()
            ));
            // Force immediate brush sync on newly created XAML element (e.g. Task View or Overflow just opened!)
            self.last_seq = u32::MAX;
            self.sync_appearance();
        }
    }

    fn on_tree_remove(&mut self, handle: InstanceHandle) {
        self.parents.remove(&handle);
        self.names.remove(&handle);
        self.types.remove(&handle);
        self.taskbar_fills.remove(&handle);
        self.taskbar_strokes.remove(&handle);
        self.overflow_borders.remove(&handle);
        self.taskview_bars.remove(&handle);
        self.buttons.remove(&handle);
    }

    unsafe fn set_elem_prop(
        vts2: *mut IVisualTreeService2Raw,
        handle: InstanceHandle,
        st: &mut StyledElement,
        prop_name: &'static str,
        new_val: InstanceHandle,
    ) {
        let entry = if let Some(e) = st.props.get_mut(prop_name) {
            e
        } else {
            let pw = wide_null(prop_name);
            let mut idx: u32 = u32::MAX;
            if ((*(*vts2).lpVtbl).GetPropertyIndex)(vts2 as *mut c_void, handle, pw.as_ptr(), &mut idx)
                != S_OK
                || idx == u32::MAX
            {
                return;
            }
            let mut orig: InstanceHandle = 0;
            let _ = ((*(*vts2).lpVtbl).GetProperty)(vts2 as *mut c_void, handle, idx, &mut orig);
            st.props.insert(
                prop_name,
                SavedProp {
                    idx,
                    orig,
                    overridden: false,
                },
            );
            st.props.get_mut(prop_name).unwrap()
        };
        if ((*(*vts2).lpVtbl).SetProperty)(vts2 as *mut c_void, handle, new_val, entry.idx) == S_OK
        {
            entry.overridden = true;
        }
    }

    unsafe fn restore_elem_props(
        vts2: *mut IVisualTreeService2Raw,
        handle: InstanceHandle,
        st: &mut StyledElement,
    ) {
        for sp in st.props.values_mut() {
            if sp.overridden {
                if sp.orig != 0 {
                    let _ =
                        ((*(*vts2).lpVtbl).SetProperty)(vts2 as *mut c_void, handle, sp.orig, sp.idx);
                } else {
                    let _ = ((*(*vts2).lpVtbl).ClearProperty)(vts2 as *mut c_void, handle, sp.idx);
                }
                sp.overridden = false;
            }
        }
    }

    unsafe fn ensure_taskbar_subclasses(&mut self, active: bool) {
        let prev = SUBCLASS_BLACK_ACTIVE.swap(if active { 1 } else { 0 }, Ordering::SeqCst);
        let mut bars = Vec::with_capacity(4);
        let primary_cls = wide_null("Shell_TrayWnd");
        let p = FindWindowW(primary_cls.as_ptr(), null());
        if p != 0 {
            bars.push(p);
        }
        let sec_cls = wide_null("Shell_SecondaryTrayWnd");
        let mut after: HWND = 0;
        loop {
            let s = FindWindowExW(0, after, sec_cls.as_ptr(), null());
            if s == 0 {
                break;
            }
            bars.push(s);
            after = s;
        }

        if active {
            for &tb in &bars {
                if !self.subclassed_taskbars.contains(&tb)
                    && SetWindowSubclass(tb, taskbar_black_subclass_proc, 0x424C_4A01, 0) != 0
                {
                    self.subclassed_taskbars.insert(tb);
                }
                if prev == 0 {
                    let _ = InvalidateRect(tb, null(), 1);
                }
            }
        } else if prev != 0 {
            for tb in self.subclassed_taskbars.drain() {
                let _ = RemoveWindowSubclass(tb, taskbar_black_subclass_proc, 0x424C_4A01);
                let _ = InvalidateRect(tb, null(), 1);
            }
        }
    }

    unsafe fn restore_all_buttons(&mut self) {
        for (&btn_h, sp) in self.buttons.iter_mut() {
            if sp.attached && sp.orig_rt_idx != u32::MAX {
                if sp.orig_rt_val != 0 {
                    let _ = ((*(*self.vts2).lpVtbl).SetProperty)(
                        self.vts2 as *mut c_void,
                        btn_h,
                        sp.orig_rt_val,
                        sp.orig_rt_idx,
                    );
                } else {
                    let _ = ((*(*self.vts2).lpVtbl).ClearProperty)(
                        self.vts2 as *mut c_void,
                        btn_h,
                        sp.orig_rt_idx,
                    );
                }
                sp.attached = false;
                sp.cur_lift = 0.0;
                sp.vel_lift = 0.0;
                sp.cur_scale = 1.0;
                sp.vel_scale = 0.0;
            }
        }
    }

    unsafe fn restore_everything_to_stock(&mut self) {
        if self.restored_clean {
            return;
        }
        for (&h, st) in self.taskbar_fills.iter_mut() {
            Self::restore_elem_props(self.vts2, h, st);
        }
        for (&h, st) in self.taskbar_strokes.iter_mut() {
            Self::restore_elem_props(self.vts2, h, st);
        }
        for (&h, st) in self.overflow_borders.iter_mut() {
            Self::restore_elem_props(self.vts2, h, st);
        }
        for (&h, st) in self.taskview_bars.iter_mut() {
            Self::restore_elem_props(self.vts2, h, st);
        }
        self.restore_all_buttons();
        if !self.taskbar_fills.is_empty() {
            self.ensure_taskbar_subclasses(false);
        }
        self.restored_clean = true;
    }

    unsafe fn is_owner_alive(pid: u32) -> bool {
        if pid == 0 {
            return false;
        }
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h == 0 {
            return false;
        }
        let mut code: DWORD = 0;
        let ok = GetExitCodeProcess(h, &mut code) != 0 && code == STILL_ACTIVE;
        let _ = CloseHandle(h);
        ok
    }

    unsafe fn sync_appearance(&mut self) {
        if !self.try_connect_shm() || self.shm_ptr.is_null() {
            return;
        }
        let state = *self.shm_ptr;
        if state.magic != SHM_MAGIC || state.version != SHM_VERSION {
            return;
        }

        // Write live telemetry counts back from whichever XAML island owns each target
        (*self.shm_ptr).tap_attached = 1;
        if !self.taskbar_fills.is_empty() {
            (*self.shm_ptr).tracked_taskbars = self.taskbar_fills.len() as u32;
        }
        if !self.overflow_borders.is_empty() {
            (*self.shm_ptr).tracked_overflows = self.overflow_borders.len() as u32;
        }
        if !self.taskview_bars.is_empty() {
            (*self.shm_ptr).tracked_taskview_bars = self.taskview_bars.len() as u32;
        }
        if !self.buttons.is_empty() {
            (*self.shm_ptr).tracked_buttons = self.buttons.len() as u32;
        }

        // Auto-restore if owner process exited or requested restore
        if state.restore_and_detach != 0 || !Self::is_owner_alive(state.owner_pid) {
            self.restore_everything_to_stock();
            return;
        }

        if state.seq == self.last_seq {
            return;
        }
        self.last_seq = state.seq;
        self.restored_clean = false;

        // 1. Taskbar Fill & 1px Top Stroke (only on the XAML thread that owns TaskbarFrame!)
        if !self.taskbar_fills.is_empty() {
            if state.tb_enabled != 0 && state.tb_mode != 0 {
                self.ensure_taskbar_subclasses(true);
                let eff_mode = if state.tb_autohide_tucked != 0 {
                    1 // Force 100% Clear (0 opacity) when auto-hidden tucked so 0px line peeks at bottom!
                } else {
                    state.tb_mode
                };
                if let Some(fill_brush) =
                    build_brush_handle(self.diag, eff_mode, state.tb_color_argb)
                {
                    for (&h, st) in self.taskbar_fills.iter_mut() {
                        Self::set_elem_prop(self.vts2, h, st, "Fill", fill_brush);
                    }
                }
                let show_line = state.tb_show_border != 0 && state.tb_autohide_tucked == 0;
                if show_line {
                    for (&h, st) in self.taskbar_strokes.iter_mut() {
                        Self::restore_elem_props(self.vts2, h, st);
                    }
                } else if let Some(clear_brush) = build_brush_handle(self.diag, 1, 0) {
                    for (&h, st) in self.taskbar_strokes.iter_mut() {
                        Self::set_elem_prop(self.vts2, h, st, "Fill", clear_brush);
                    }
                }
            } else {
                self.ensure_taskbar_subclasses(false);
                for (&h, st) in self.taskbar_fills.iter_mut() {
                    Self::restore_elem_props(self.vts2, h, st);
                }
                for (&h, st) in self.taskbar_strokes.iter_mut() {
                    Self::restore_elem_props(self.vts2, h, st);
                }
            }
        }

        // 2. System Tray Overflow (^) Rounded Inner Border (Zero outer rectangular frame!)
        if state.tray_overflow_enabled != 0 && state.tray_overflow_mode != 0 {
            if let Some(ov_brush) =
                build_brush_handle(self.diag, state.tray_overflow_mode, state.tray_overflow_argb)
            {
                for (&h, st) in self.overflow_borders.iter_mut() {
                    Self::set_elem_prop(self.vts2, h, st, "Background", ov_brush);
                }
            }
            if state.tray_overflow_mode == 1 {
                if let Some(clear_b) = build_brush_handle(self.diag, 1, 0) {
                    for (&h, st) in self.overflow_borders.iter_mut() {
                        Self::set_elem_prop(self.vts2, h, st, "BorderBrush", clear_b);
                    }
                }
            }
        } else {
            for (&h, st) in self.overflow_borders.iter_mut() {
                Self::restore_elem_props(self.vts2, h, st);
            }
        }

        // 3. Three-Finger Swipe Up (Win+Tab Task View) Virtual Desktops Bottom Bar
        if state.taskview_bar_enabled != 0 && state.taskview_bar_mode != 0 {
            if let Some(tv_brush) =
                build_brush_handle(self.diag, state.taskview_bar_mode, state.taskview_bar_argb)
            {
                for (&h, st) in self.taskview_bars.iter_mut() {
                    Self::set_elem_prop(self.vts2, h, st, "Background", tv_brush);
                }
            }
            if state.taskview_bar_mode == 1 {
                if let Some(clear_b) = build_brush_handle(self.diag, 1, 0) {
                    for (&h, st) in self.taskview_bars.iter_mut() {
                        Self::set_elem_prop(self.vts2, h, st, "BorderBrush", clear_b);
                    }
                }
            }
        } else {
            for (&h, st) in self.taskview_bars.iter_mut() {
                Self::restore_elem_props(self.vts2, h, st);
            }
        }

        if state.hover_enabled == 0 {
            self.restore_all_buttons();
        }
    }

    unsafe fn hit_test_button_at(&self, x: i32, y: i32) -> Option<InstanceHandle> {
        let rc = RECT {
            left: x,
            top: y,
            right: x + 1,
            bottom: y + 1,
        };
        let mut count: u32 = 0;
        let mut arr: *mut InstanceHandle = null_mut();
        let hr = ((*(*self.diag).lpVtbl).HitTest)(
            self.diag as *mut c_void,
            rc,
            &mut count,
            &mut arr,
        );
        if hr != S_OK || arr.is_null() || count == 0 {
            if !arr.is_null() {
                CoTaskMemFree(arr as *mut c_void);
            }
            return None;
        }
        let slice = std::slice::from_raw_parts(arr, count as usize);
        let mut found = None;
        'outer: for &h in slice {
            let mut cur = h;
            for _ in 0..20 {
                if self.buttons.contains_key(&cur) {
                    found = Some(cur);
                    break 'outer;
                }
                match self.parents.get(&cur) {
                    Some(&p) if p != 0 && p != cur => cur = p,
                    _ => break,
                }
            }
        }
        CoTaskMemFree(arr as *mut c_void);
        found
    }

    unsafe fn set_double_prop(&self, obj: InstanceHandle, idx: u32, val: f32) {
        if idx == u32::MAX {
            return;
        }
        let t_bstr = OwnedBstr::new("Double");
        let v_str = format!("{val:.3}");
        let v_bstr = OwnedBstr::new(&v_str);
        let mut val_h: InstanceHandle = 0;
        if ((*(*self.vts2).lpVtbl).CreateInstance)(
            self.vts2 as *mut c_void,
            t_bstr.0,
            v_bstr.0,
            &mut val_h,
        ) == S_OK
            && val_h != 0
        {
            let _ = ((*(*self.vts2).lpVtbl).SetProperty)(self.vts2 as *mut c_void, obj, val_h, idx);
        }
    }

    unsafe fn tick_hover_springs(&mut self) {
        if self.shm_ptr.is_null() {
            return;
        }
        let state = *self.shm_ptr;
        if state.magic != SHM_MAGIC
            || state.restore_and_detach != 0
            || state.hover_enabled == 0
            || self.buttons.is_empty()
        {
            return;
        }

        // Fast cursor-in-taskbar check (0.00% CPU when mouse is elsewhere on screen!)
        let mut pt = POINT::default();
        let mut over_tb = false;
        if GetCursorPos(&mut pt) != 0 {
            let p_cls = wide_null("Shell_TrayWnd");
            let tb = FindWindowW(p_cls.as_ptr(), null());
            let mut rc = RECT::default();
            if tb != 0 && GetWindowRect(tb, &mut rc) != 0 {
                over_tb = pt.x >= rc.left
                    && pt.x <= rc.right
                    && pt.y >= rc.top - 14
                    && pt.y <= rc.bottom + 4;
            }
            if !over_tb {
                let s_cls = wide_null("Shell_SecondaryTrayWnd");
                let mut after = 0;
                loop {
                    let s = FindWindowExW(0, after, s_cls.as_ptr(), null());
                    if s == 0 {
                        break;
                    }
                    let mut src = RECT::default();
                    if GetWindowRect(s, &mut src) != 0
                        && pt.x >= src.left
                        && pt.x <= src.right
                        && pt.y >= src.top - 14
                        && pt.y <= src.bottom + 4
                    {
                        over_tb = true;
                        break;
                    }
                    after = s;
                }
            }
        }

        let any_moving = self
            .buttons
            .values()
            .any(|b| b.cur_lift.abs() > 0.08 || (b.cur_scale - 1.0).abs() > 0.003);
        if !over_tb && !any_moving {
            return;
        }

        let hovered = if over_tb {
            self.hit_test_button_at(pt.x, pt.y)
        } else {
            None
        };
        let (neighbor_l, neighbor_r) = if over_tb && state.hover_mode == 2 && hovered.is_some() {
            (
                self.hit_test_button_at(pt.x - 44, pt.y),
                self.hit_test_button_at(pt.x + 44, pt.y),
            )
        } else {
            (None, None)
        };

        let max_lift = state.hover_lift_px.clamp(2.0, 16.0);
        let max_scale = if state.hover_mode == 0 {
            1.0
        } else {
            state.hover_scale.clamp(1.0, 1.40)
        };
        let speed = state.hover_speed.clamp(0.4, 2.5);
        let dt: f32 = 0.016;
        let stiffness: f32 = 340.0 * speed;
        let damping: f32 = 28.0 * speed.sqrt();

        let btn_keys: Vec<InstanceHandle> = self.buttons.keys().copied().collect();
        for btn_h in btn_keys {
            let weight = if Some(btn_h) == hovered {
                1.0
            } else if (Some(btn_h) == neighbor_l || Some(btn_h) == neighbor_r)
                && Some(btn_h) != hovered
            {
                0.45
            } else {
                0.0
            };

            let target_lift = -max_lift * weight;
            let target_scale = 1.0 + (max_scale - 1.0) * weight;

            let mut need_apply = false;
            let mut new_lift = 0.0;
            let mut new_scale = 1.0;
            let mut tf_h = 0;
            let mut ty_idx = u32::MAX;
            let mut sx_idx = u32::MAX;
            let mut sy_idx = u32::MAX;

            if let Some(sp) = self.buttons.get_mut(&btn_h) {
                let d_lift = sp.cur_lift - target_lift;
                let d_scale = sp.cur_scale - target_scale;
                if weight == 0.0
                    && d_lift.abs() <= 0.08
                    && sp.vel_lift.abs() <= 0.2
                    && d_scale.abs() <= 0.003
                {
                    if sp.cur_lift != 0.0 || (sp.cur_scale - 1.0).abs() > 0.0001 {
                        sp.cur_lift = 0.0;
                        sp.vel_lift = 0.0;
                        sp.cur_scale = 1.0;
                        sp.vel_scale = 0.0;
                        need_apply = sp.attached;
                    }
                } else {
                    // Ensure CompositeTransform is created and attached to RenderTransform
                    if !sp.attached {
                        let rt_w = wide_null("RenderTransform");
                        let mut rt_idx = u32::MAX;
                        if ((*(*self.vts2).lpVtbl).GetPropertyIndex)(
                            self.vts2 as *mut c_void,
                            btn_h,
                            rt_w.as_ptr(),
                            &mut rt_idx,
                        ) == S_OK
                            && rt_idx != u32::MAX
                        {
                            let mut orig_rt = 0;
                            let _ = ((*(*self.vts2).lpVtbl).GetProperty)(
                                self.vts2 as *mut c_void,
                                btn_h,
                                rt_idx,
                                &mut orig_rt,
                            );
                            if let Some(created_tf) = xaml_load_and_register(
                                self.diag,
                                "<CompositeTransform xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\" CenterX=\"20\" CenterY=\"24\"/>",
                            ) {
                                let mut i_ty = u32::MAX;
                                let mut i_sx = u32::MAX;
                                let mut i_sy = u32::MAX;
                                let _ = ((*(*self.vts2).lpVtbl).GetPropertyIndex)(
                                    self.vts2 as *mut c_void,
                                    created_tf,
                                    wide_null("TranslateY").as_ptr(),
                                    &mut i_ty,
                                );
                                let _ = ((*(*self.vts2).lpVtbl).GetPropertyIndex)(
                                    self.vts2 as *mut c_void,
                                    created_tf,
                                    wide_null("ScaleX").as_ptr(),
                                    &mut i_sx,
                                );
                                let _ = ((*(*self.vts2).lpVtbl).GetPropertyIndex)(
                                    self.vts2 as *mut c_void,
                                    created_tf,
                                    wide_null("ScaleY").as_ptr(),
                                    &mut i_sy,
                                );
                                if ((*(*self.vts2).lpVtbl).SetProperty)(
                                    self.vts2 as *mut c_void,
                                    btn_h,
                                    created_tf,
                                    rt_idx,
                                ) == S_OK
                                {
                                    sp.tf_handle = created_tf;
                                    sp.ty_idx = i_ty;
                                    sp.sx_idx = i_sx;
                                    sp.sy_idx = i_sy;
                                    sp.orig_rt_idx = rt_idx;
                                    sp.orig_rt_val = orig_rt;
                                    sp.attached = true;
                                }
                            }
                        }
                    }

                    let acc_l = -stiffness * (sp.cur_lift - target_lift) - damping * sp.vel_lift;
                    sp.vel_lift += acc_l * dt;
                    sp.cur_lift += sp.vel_lift * dt;

                    let acc_s = -stiffness * (sp.cur_scale - target_scale) - damping * sp.vel_scale;
                    sp.vel_scale += acc_s * dt;
                    sp.cur_scale += sp.vel_scale * dt;

                    need_apply = sp.attached;
                    new_lift = sp.cur_lift;
                    new_scale = sp.cur_scale;
                }
                tf_h = sp.tf_handle;
                ty_idx = sp.ty_idx;
                sx_idx = sp.sx_idx;
                sy_idx = sp.sy_idx;
            }

            if need_apply && tf_h != 0 {
                self.set_double_prop(tf_h, ty_idx, new_lift);
                if state.hover_mode != 0 || (new_scale - 1.0).abs() > 0.001 {
                    self.set_double_prop(tf_h, sx_idx, new_scale);
                    self.set_double_prop(tf_h, sy_idx, new_scale);
                }
            }
        }
    }
}

unsafe extern "system" fn tap_msg_wndproc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_BLJ_TAP_SYNC || msg == WM_TIMER {
        let _ = std::panic::catch_unwind(|| {
            ENGINE.with(|cell| {
                if let Some(eng) = cell.borrow_mut().as_mut() {
                    eng.sync_appearance();
                    if msg == WM_TIMER {
                        eng.tick_hover_springs();
                    }
                }
            });
        });
        return 0;
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

// ============================================================================
// COM `IVisualTreeServiceCallback2` + `IObjectWithSite` + `IClassFactory`
// ============================================================================

#[repr(C)]
struct CallbackVtbl {
    base: IUnknownVtbl,
    OnVisualTreeChange: unsafe extern "system" fn(
        *mut c_void,
        ParentChildRelation,
        VisualElement,
        i32,
    ) -> HRESULT,
    OnElementStateChanged:
        unsafe extern "system" fn(*mut c_void, InstanceHandle, i32, PCWSTR) -> HRESULT,
}

#[repr(C)]
struct TapCallbackObj {
    lpVtbl: *const CallbackVtbl,
    refs: AtomicU32,
    diag: *mut IXamlDiagnosticsRaw,
    vts2: *mut IVisualTreeService2Raw,
}

unsafe extern "system" fn cb_qi(
    this: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if ppv.is_null() || riid.is_null() {
        return E_POINTER;
    }
    let id = *riid;
    if id == IID_IUNKNOWN
        || id == IID_IVISUALTREESERVICECALLBACK
        || id == IID_IVISUALTREESERVICECALLBACK2
    {
        *ppv = this;
        cb_addref(this);
        S_OK
    } else {
        *ppv = null_mut();
        E_NOINTERFACE
    }
}

unsafe extern "system" fn cb_addref(this: *mut c_void) -> ULONG {
    let obj = &*(this as *const TapCallbackObj);
    obj.refs.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn cb_release(this: *mut c_void) -> ULONG {
    let obj = &*(this as *const TapCallbackObj);
    let prev = obj.refs.fetch_sub(1, Ordering::Release);
    if prev == 1 {
        std::sync::atomic::fence(Ordering::Acquire);
        drop(Box::from_raw(this as *mut TapCallbackObj));
        0
    } else {
        prev - 1
    }
}

unsafe extern "system" fn cb_on_tree_change(
    this: *mut c_void,
    relation: ParentChildRelation,
    element: VisualElement,
    mutation_type: i32,
) -> HRESULT {
    let _ = std::panic::catch_unwind(|| {
        let cb = &*(this as *const TapCallbackObj);
        UiThreadEngine::ensure_init(cb.diag, cb.vts2);
        if mutation_type == 0 {
            // Add: BSTR ownership is transferred to us — parse and free all 4 BSTRs!
            ENGINE.with(|cell| {
                if let Some(eng) = cell.borrow_mut().as_mut() {
                    eng.on_tree_add(&relation, &element);
                }
            });
            if !element.SrcInfo.FileName.is_null() {
                SysFreeString(element.SrcInfo.FileName);
            }
            if !element.SrcInfo.Hash.is_null() {
                SysFreeString(element.SrcInfo.Hash);
            }
            if !element.Type.is_null() {
                SysFreeString(element.Type);
            }
            if !element.Name.is_null() {
                SysFreeString(element.Name);
            }
        } else {
            // Remove: ONLY `element.Handle` is valid!
            ENGINE.with(|cell| {
                if let Some(eng) = cell.borrow_mut().as_mut() {
                    eng.on_tree_remove(element.Handle);
                }
            });
        }
    });
    S_OK
}

unsafe extern "system" fn cb_on_state_changed(
    _this: *mut c_void,
    _element: InstanceHandle,
    _state: i32,
    _ctx: PCWSTR,
) -> HRESULT {
    S_OK
}

static CALLBACK_VTBL: CallbackVtbl = CallbackVtbl {
    base: IUnknownVtbl {
        QueryInterface: cb_qi,
        AddRef: cb_addref,
        Release: cb_release,
    },
    OnVisualTreeChange: cb_on_tree_change,
    OnElementStateChanged: cb_on_state_changed,
};

#[repr(C)]
struct ObjectWithSiteVtbl {
    base: IUnknownVtbl,
    SetSite: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
    GetSite: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
struct TapSiteObj {
    lpVtbl: *const ObjectWithSiteVtbl,
    refs: AtomicU32,
    site: AtomicIsize,
}

unsafe extern "system" fn site_qi(
    this: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if ppv.is_null() || riid.is_null() {
        return E_POINTER;
    }
    let id = *riid;
    if id == IID_IUNKNOWN || id == IID_IOBJECTWITHSITE {
        *ppv = this;
        site_addref(this);
        S_OK
    } else {
        *ppv = null_mut();
        E_NOINTERFACE
    }
}

unsafe extern "system" fn site_addref(this: *mut c_void) -> ULONG {
    let obj = &*(this as *const TapSiteObj);
    obj.refs.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn site_release(this: *mut c_void) -> ULONG {
    let obj = &*(this as *const TapSiteObj);
    let prev = obj.refs.fetch_sub(1, Ordering::Release);
    if prev == 1 {
        std::sync::atomic::fence(Ordering::Acquire);
        let old = obj.site.swap(0, Ordering::SeqCst) as *mut IUnknownRaw;
        if !old.is_null() {
            let _ = ((*(*old).lpVtbl).Release)(old as *mut c_void);
        }
        drop(Box::from_raw(this as *mut TapSiteObj));
        0
    } else {
        prev - 1
    }
}

unsafe extern "system" fn site_set_site(this: *mut c_void, punk_site: *mut c_void) -> HRESULT {
    let _ = std::panic::catch_unwind(|| {
        let obj = &*(this as *const TapSiteObj);
        let old = obj.site.swap(punk_site as isize, Ordering::SeqCst) as *mut IUnknownRaw;
        if !old.is_null() {
            let _ = ((*(*old).lpVtbl).Release)(old as *mut c_void);
        }
        if punk_site.is_null() {
            return;
        }
        let unk = punk_site as *mut IUnknownRaw;
        let _ = ((*(*unk).lpVtbl).AddRef)(punk_site);

        let mut diag_ptr: *mut c_void = null_mut();
        let mut vts_ptr: *mut c_void = null_mut();
        let hr1 = ((*(*unk).lpVtbl).QueryInterface)(punk_site, &IID_IXAMLDIAGNOSTICS, &mut diag_ptr);
        // Query IVisualTreeService3 first, falling back to VTS2 / VTS!
        let mut hr2 =
            ((*(*unk).lpVtbl).QueryInterface)(punk_site, &IID_IVISUALTREESERVICE3, &mut vts_ptr);
        if hr2 != S_OK || vts_ptr.is_null() {
            hr2 = ((*(*unk).lpVtbl).QueryInterface)(
                punk_site,
                &IID_IVISUALTREESERVICE2,
                &mut vts_ptr,
            );
        }
        if hr2 != S_OK || vts_ptr.is_null() {
            hr2 = ((*(*unk).lpVtbl).QueryInterface)(
                punk_site,
                &IID_IVISUALTREESERVICE,
                &mut vts_ptr,
            );
        }
        tap_log(&format!(
            "SetSite: hr_diag=0x{:08X} hr_vts=0x{:08X} diag=0x{:X} vts=0x{:X}",
            hr1 as u32, hr2 as u32, diag_ptr as usize, vts_ptr as usize
        ));
        if hr1 == S_OK && hr2 == S_OK && !diag_ptr.is_null() && !vts_ptr.is_null() {
            // Avoid double-advising the exact same IXamlDiagnostics instance in this DLL!
            static ADVISED_DIAGS: std::sync::OnceLock<std::sync::Mutex<HashSet<usize>>> =
                std::sync::OnceLock::new();
            let set_mtx = ADVISED_DIAGS.get_or_init(|| std::sync::Mutex::new(HashSet::new()));
            if let Ok(mut guard) = set_mtx.lock() {
                if !guard.insert(diag_ptr as usize) {
                    return;
                }
            }

            let cb = Box::into_raw(Box::new(TapCallbackObj {
                lpVtbl: &CALLBACK_VTBL,
                refs: AtomicU32::new(1),
                diag: diag_ptr as *mut IXamlDiagnosticsRaw,
                vts2: vts_ptr as *mut IVisualTreeService2Raw,
            }));
            let vts_addr = vts_ptr as isize;
            let cb_addr = cb as isize;

            // Spawn detached thread for AdviseVisualTreeChange to avoid ALPC UI-thread deadlock
            std::thread::spawn(move || {
                let vts = vts_addr as *mut IVisualTreeService2Raw;
                let cb_ptr = cb_addr as *mut c_void;
                let hr_adv =
                    ((*(*vts).lpVtbl).AdviseVisualTreeChange)(vts as *mut c_void, cb_ptr);
                tap_log(&format!("AdviseVisualTreeChange -> hr=0x{:08X}", hr_adv as u32));
                let _ = cb_release(cb_ptr);
            });
        }
    });
    S_OK
}

unsafe extern "system" fn site_get_site(
    this: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if ppv.is_null() || riid.is_null() {
        return E_POINTER;
    }
    let obj = &*(this as *const TapSiteObj);
    let s = obj.site.load(Ordering::SeqCst) as *mut IUnknownRaw;
    if s.is_null() {
        *ppv = null_mut();
        return E_NOINTERFACE;
    }
    ((*(*s).lpVtbl).QueryInterface)(s as *mut c_void, riid, ppv)
}

static SITE_VTBL: ObjectWithSiteVtbl = ObjectWithSiteVtbl {
    base: IUnknownVtbl {
        QueryInterface: site_qi,
        AddRef: site_addref,
        Release: site_release,
    },
    SetSite: site_set_site,
    GetSite: site_get_site,
};

#[repr(C)]
struct ClassFactoryVtbl {
    base: IUnknownVtbl,
    CreateInstance: unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        *const GUID,
        *mut *mut c_void,
    ) -> HRESULT,
    LockServer: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
}

#[repr(C)]
struct ClassFactoryObj {
    lpVtbl: *const ClassFactoryVtbl,
}

unsafe extern "system" fn cf_qi(
    this: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if ppv.is_null() || riid.is_null() {
        return E_POINTER;
    }
    let id = *riid;
    if id == IID_IUNKNOWN || id == IID_ICLASSFACTORY {
        *ppv = this;
        S_OK
    } else {
        *ppv = null_mut();
        E_NOINTERFACE
    }
}

unsafe extern "system" fn cf_addref(_this: *mut c_void) -> ULONG {
    2
}

unsafe extern "system" fn cf_release(_this: *mut c_void) -> ULONG {
    1
}

unsafe extern "system" fn cf_create_instance(
    _this: *mut c_void,
    punk_outer: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = null_mut();
    if !punk_outer.is_null() {
        return CLASS_E_NOAGGREGATION;
    }
    let obj = Box::into_raw(Box::new(TapSiteObj {
        lpVtbl: &SITE_VTBL,
        refs: AtomicU32::new(1),
        site: AtomicIsize::new(0),
    }));
    let hr = site_qi(obj as *mut c_void, riid, ppv);
    let _ = site_release(obj as *mut c_void);
    hr
}

unsafe extern "system" fn cf_lock_server(_this: *mut c_void, _lock: BOOL) -> HRESULT {
    S_OK
}

static CF_VTBL: ClassFactoryVtbl = ClassFactoryVtbl {
    base: IUnknownVtbl {
        QueryInterface: cf_qi,
        AddRef: cf_addref,
        Release: cf_release,
    },
    CreateInstance: cf_create_instance,
    LockServer: cf_lock_server,
};

static mut STATIC_FACTORY: ClassFactoryObj = ClassFactoryObj { lpVtbl: &CF_VTBL };

#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(
    rclsid: *const GUID,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if ppv.is_null() || rclsid.is_null() || riid.is_null() {
        return E_POINTER;
    }
    *ppv = null_mut();
    if *rclsid != CLSID_BLJ_XAML_TAP {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    cf_qi(&raw mut STATIC_FACTORY as *mut c_void, riid, ppv)
}

#[no_mangle]
pub unsafe extern "system" fn DllCanUnloadNow() -> HRESULT {
    S_FALSE
}
