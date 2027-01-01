use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    io,
    os::windows::io::{FromRawHandle, OwnedHandle},
    ptr, thread,
    time::Duration,
};
use windows_sys::{
    Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM},
        System::Threading::CreateMutexW,
        UI::WindowsAndMessaging::{
            EnumWindows, GetPropW, IsIconic, SW_RESTORE, SetForegroundWindow, SetPropW,
            ShowWindowAsync,
        },
    },
    core::w,
};

const MARK: *const u16 = w!("NoteRust.MainWindow.824B96DB");

pub fn register(window: &gpui::Window) -> io::Result<()> {
    let handle =
        HasWindowHandle::window_handle(window).map_err(|e| io::Error::other(e.to_string()))?;
    let RawWindowHandle::Win32(raw) = handle.as_raw() else {
        unreachable!()
    };
    let hwnd = raw.hwnd.get() as HWND;
    // The marker belongs to this HWND and disappears when Windows destroys it.
    if unsafe { SetPropW(hwnd, MARK, hwnd) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

unsafe extern "system" fn find_main(hwnd: HWND, data: LPARAM) -> i32 {
    // EnumWindows calls synchronously with a pointer to the local result below.
    unsafe {
        if GetPropW(hwnd, MARK) == hwnd {
            *(data as *mut HWND) = hwnd;
            return 0;
        }
    }
    1
}

pub fn acquire() -> io::Result<Option<OwnedHandle>> {
    // Keep the handle alive throughout Application::run. Windows releases it on exit.
    let mutex = unsafe { CreateMutexW(ptr::null(), 0, w!(r"Local\NoteRust.824B96DB")) };
    if mutex.is_null() {
        return Err(io::Error::last_os_error());
    }
    let exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let guard = unsafe { OwnedHandle::from_raw_handle(mutex) };
    if !exists {
        return Ok(Some(guard));
    }
    // A simultaneous launch can arrive before GPUI creates its window.
    for _ in 0..100 {
        let mut hwnd: HWND = ptr::null_mut();
        unsafe {
            EnumWindows(Some(find_main), (&raw mut hwnd) as LPARAM);
            if !hwnd.is_null() {
                if IsIconic(hwnd) != 0 {
                    ShowWindowAsync(hwnd, SW_RESTORE);
                }
                SetForegroundWindow(hwnd);
                return Ok(None);
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        "NoteRust уже запущен, но окно пока недоступно.",
    ))
}
