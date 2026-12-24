//! Optional Explorer integration. Invoked only by --register-project-files.
use std::{io, os::windows::ffi::OsStrExt, path::Path, ptr};
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS},
    System::Registry::*,
    UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify},
};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn check(code: u32) -> io::Result<()> {
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code as i32))
    }
}

fn assigned(root: HKEY, path: &str, name: &str) -> io::Result<bool> {
    let mut bytes = 0;
    // SAFETY: NUL-terminated inputs, the API only returns the size.
    let code = unsafe {
        RegGetValueW(
            root,
            wide(path).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_SZ,
            ptr::null_mut(),
            ptr::null_mut(),
            &mut bytes,
        )
    };
    if matches!(code, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) {
        return Ok(false);
    }
    check(code)?;
    Ok(bytes > 2)
}

fn set(path: &str, name: &str, kind: u32, data: &[u16]) -> io::Result<()> {
    let path = wide(&format!(r"Software\Classes\{path}"));
    // SAFETY: The slices are borrowed only during each call. Close our key
    // even if setting its value fails.
    unsafe {
        let mut key = ptr::null_mut();
        check(RegCreateKeyW(HKEY_CURRENT_USER, path.as_ptr(), &mut key))?;
        let code = RegSetKeyValueW(
            key,
            ptr::null(),
            wide(name).as_ptr(),
            kind,
            data.as_ptr().cast(),
            std::mem::size_of_val(data) as u32,
        );
        RegCloseKey(key);
        check(code)
    }
}

fn quoted(exe: &Path, suffix: &str) -> Vec<u16> {
    [b'"' as u16]
        .into_iter()
        .chain(exe.as_os_str().encode_wide())
        .chain([b'"' as u16])
        .chain(wide(suffix))
        .collect()
}

pub fn register() -> io::Result<()> {
    let exe = std::env::current_exe()?;
    let taken = assigned(HKEY_CLASSES_ROOT, ".uv", "")?
        || assigned(
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.uv\UserChoice",
            "ProgId",
        )?;
    set("uv3D.Project", "", REG_SZ, &wide("uv3D Project"))?;
    set(r"uv3D.Project\DefaultIcon", "", REG_SZ, &quoted(&exe, ",0"))?;
    set(
        r"uv3D.Project\shell\open\command",
        "",
        REG_SZ,
        &quoted(&exe, " \"%1\""),
    )?;
    set(r".uv\OpenWithProgids", "uv3D.Project", REG_NONE, &[])?;
    if !taken {
        set(".uv", "", REG_SZ, &wide("uv3D.Project"))?;
    }
    // SAFETY: SHCNE_ASSOCCHANGED requires null item arguments.
    unsafe {
        SHChangeNotify(
            SHCNE_ASSOCCHANGED as i32,
            SHCNF_IDLIST,
            ptr::null(),
            ptr::null(),
        )
    };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explorer_command_quotes_executable_and_project() {
        let path = Path::new(r"C:\My 工作\uv3d.exe");
        assert_eq!(
            quoted(path, " \"%1\""),
            wide(r#""C:\My 工作\uv3d.exe" "%1""#)
        );
    }
}
