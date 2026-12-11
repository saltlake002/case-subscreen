//! On-demand loading of the system Direct2D and DirectWrite factories.
//!
//! By resolving `D2D1CreateFactory` and `DWriteCreateFactory` via `LoadLibraryW` + `GetProcAddress`,
//! `d2d1.dll` and `dwrite.dll` are completely removed from the executable's static Import Table.
//! In pure Taskbar Pixel Bar / USB-only mode, Windows never maps Direct2D, DirectWrite, or WARP.

use std::ffi::c_void;
use std::ptr;
use windows::core::{Error, Interface, GUID, HRESULT};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Factory, D2D1_FACTORY_OPTIONS, D2D1_FACTORY_TYPE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, DWRITE_FACTORY_TYPE, DWRITE_FACTORY_TYPE_SHARED,
};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use std::sync::Mutex;

type FnD2D1CreateFactory = unsafe extern "system" fn(
    factory_type: D2D1_FACTORY_TYPE,
    riid: *const GUID,
    options: *const D2D1_FACTORY_OPTIONS,
    factory: *mut *mut c_void,
) -> HRESULT;

type FnDWriteCreateFactory = unsafe extern "system" fn(
    factory_type: DWRITE_FACTORY_TYPE,
    iid: *const GUID,
    factory: *mut *mut c_void,
) -> HRESULT;

pub fn create_d2d_factory_single_threaded() -> windows::core::Result<ID2D1Factory> {
    unsafe {
        let dll: Vec<u16> = "d2d1.dll\0".encode_utf16().collect();
        static MODULE: Mutex<usize> = Mutex::new(0);
        let mut handle=MODULE.lock().unwrap_or_else(|e|e.into_inner());
        if *handle==0 {*handle=LoadLibraryExW(dll.as_ptr(),ptr::null_mut(),LOAD_LIBRARY_SEARCH_SYSTEM32) as usize;}
        let module=*handle as *mut c_void;
        drop(handle);
        if module.is_null() {
            return Err(Error::from_win32());
        }
        let proc = GetProcAddress(module, b"D2D1CreateFactory\0".as_ptr());
        let Some(func) = proc else {
            return Err(Error::from_win32());
        };
        let create_fn: FnD2D1CreateFactory = std::mem::transmute(func);
        let mut raw: *mut c_void = ptr::null_mut();
        let hr = create_fn(
            D2D1_FACTORY_TYPE_SINGLE_THREADED,
            &ID2D1Factory::IID,
            ptr::null(),
            &mut raw,
        );
        if hr.is_err() || raw.is_null() {
            return Err(Error::from(hr));
        }
        Ok(ID2D1Factory::from_raw(raw))
    }
}

pub fn create_dwrite_factory_shared() -> windows::core::Result<IDWriteFactory> {
    unsafe {
        let dll: Vec<u16> = "dwrite.dll\0".encode_utf16().collect();
        static MODULE: Mutex<usize> = Mutex::new(0);
        let mut handle=MODULE.lock().unwrap_or_else(|e|e.into_inner());
        if *handle==0 {*handle=LoadLibraryExW(dll.as_ptr(),ptr::null_mut(),LOAD_LIBRARY_SEARCH_SYSTEM32) as usize;}
        let module=*handle as *mut c_void;
        drop(handle);
        if module.is_null() {
            return Err(Error::from_win32());
        }
        let proc = GetProcAddress(module, b"DWriteCreateFactory\0".as_ptr());
        let Some(func) = proc else {
            return Err(Error::from_win32());
        };
        let create_fn: FnDWriteCreateFactory = std::mem::transmute(func);
        let mut raw: *mut c_void = ptr::null_mut();
        let hr = create_fn(DWRITE_FACTORY_TYPE_SHARED, &IDWriteFactory::IID, &mut raw);
        if hr.is_err() || raw.is_null() {
            return Err(Error::from(hr));
        }
        Ok(IDWriteFactory::from_raw(raw))
    }
}

/// Common labels survive repeated paints; dynamic numbers reuse a UTF-16 buffer.
#[derive(Default)]
pub struct TextBuffer {
    labels: std::collections::HashMap<String, Vec<u16>>,
    scratch: Vec<u16>,
}
impl TextBuffer {
    pub fn encode(&mut self, s: &str) -> &[u16] {
        if s.len() <= 80 && !s.bytes().any(|c| c.is_ascii_digit()) {
            if self.labels.contains_key(s) { return &self.labels[s] }
            if self.labels.len() < 192 {
                return self.labels.entry(s.to_owned()).or_insert_with(|| s.encode_utf16().collect())
            }
        }
        self.scratch.clear();
        self.scratch.extend(s.encode_utf16());
        &self.scratch
    }
}
