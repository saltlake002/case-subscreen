//! On-demand dynamic loader for `d2d1.dll` & `dwrite.dll` + working-set trimmer.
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
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Memory::SetProcessWorkingSetSizeEx;
use windows_sys::Win32::System::Threading::GetCurrentProcess;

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
        let module = LoadLibraryW(dll.as_ptr());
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
        let module = LoadLibraryW(dll.as_ptr());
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

/// Asks Windows to immediately reclaim freed working-set pages after closing
/// on-demand Direct2D/WARP windows (Monolith Studio or vertical desktop widget).
pub fn trim_process_working_set() {
    unsafe {
        let _ = SetProcessWorkingSetSizeEx(GetCurrentProcess(), usize::MAX, usize::MAX, 0);
    }
}
