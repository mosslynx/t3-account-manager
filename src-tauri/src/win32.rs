use crate::catalog::Res;
use std::{
    ffi::OsStr,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    ptr, slice,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, LocalFree, FALSE, INVALID_HANDLE_VALUE, MAX_PATH},
    Security::{
        Credentials::{
            CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE,
            CRED_TYPE_GENERIC,
        },
        Cryptography::{
            CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        },
    },
    System::{
        Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED},
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        },
        Threading::{
            OpenProcess, QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
            PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
        },
    },
    UI::{
        Controls::Dialogs::{
            GetOpenFileNameW, GetSaveFileNameW, OFN_ALLOWMULTISELECT, OFN_EXPLORER,
            OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST,
            OPENFILENAMEW,
        },
        Shell::{
            SHBrowseForFolderW, SHGetPathFromIDListW, BIF_EDITBOX, BIF_NEWDIALOGSTYLE,
            BIF_RETURNONLYFSDIRS, BROWSEINFOW,
        },
    },
};

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

pub fn dpapi_protect(data: &[u8], description: &str) -> Res<Vec<u8>> {
    let mut input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(data.len()).map_err(|_| "加密数据过大")?,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    };
    let desc = to_wide_null(description);
    let ok = unsafe {
        CryptProtectData(
            &mut input,
            desc.as_ptr(),
            ptr::null(),
            ptr::null_mut(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == FALSE || output.pbData.is_null() {
        return Err("Windows DPAPI 加密失败".into());
    }
    let result = unsafe { slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec() };
    unsafe {
        LocalFree(output.pbData as _);
    }
    Ok(result)
}

pub fn dpapi_unprotect(blob: &[u8]) -> Res<Vec<u8>> {
    let mut input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(blob.len()).map_err(|_| "密文数据过大")?,
        pbData: blob.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &mut input,
            ptr::null_mut(),
            ptr::null(),
            ptr::null_mut(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == FALSE || output.pbData.is_null() {
        return Err("Windows DPAPI 解密失败（密文可能损坏或属于其他用户/电脑）".into());
    }
    let result = unsafe { slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec() };
    unsafe {
        LocalFree(output.pbData as _);
    }
    Ok(result)
}

pub fn cred_read_utf8(target: &str) -> Option<String> {
    let wide = to_wide_null(target);
    let mut cred_ptr: *mut CREDENTIALW = ptr::null_mut();
    let ok = unsafe { CredReadW(wide.as_ptr(), CRED_TYPE_GENERIC, 0, &mut cred_ptr) };
    if ok == FALSE || cred_ptr.is_null() {
        return None;
    }
    let result = unsafe {
        let cred = &*cred_ptr;
        if cred.CredentialBlob.is_null() || cred.CredentialBlobSize == 0 {
            None
        } else {
            let bytes =
                slice::from_raw_parts(cred.CredentialBlob, cred.CredentialBlobSize as usize);
            String::from_utf8(bytes.to_vec()).ok()
        }
    };
    unsafe {
        CredFree(cred_ptr as _);
    }
    result
}

pub fn cred_write_utf8(target: &str, username: &str, value: &str) -> Res<()> {
    let mut target_w = to_wide_null(target);
    let mut user_w = to_wide_null(username);
    let bytes = value.as_bytes();
    let mut cred = CREDENTIALW {
        Flags: 0,
        Type: CRED_TYPE_GENERIC,
        TargetName: target_w.as_mut_ptr(),
        Comment: ptr::null_mut(),
        LastWritten: unsafe { std::mem::zeroed() },
        CredentialBlobSize: u32::try_from(bytes.len()).map_err(|_| "凭据内容过大")?,
        CredentialBlob: bytes.as_ptr() as *mut u8,
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        AttributeCount: 0,
        Attributes: ptr::null_mut(),
        TargetAlias: ptr::null_mut(),
        UserName: user_w.as_mut_ptr(),
    };
    let ok = unsafe { CredWriteW(&mut cred, 0) };
    if ok == FALSE {
        return Err("写入 Windows 凭据管理器失败".into());
    }
    Ok(())
}

pub fn pick_file_dialog(save: bool, default_name: &str, filter: &str) -> Res<Option<String>> {
    // Filter string uses embedded NULs like "Desc (*.t3pack)\0*.t3pack\0" — ensure double NUL termination.
    let mut filter_w: Vec<u16> = OsStr::new(filter).encode_wide().collect();
    if !filter_w.ends_with(&[0]) {
        filter_w.push(0);
    }
    filter_w.push(0);

    let mut file_buf = vec![0u16; 32768];
    if !default_name.is_empty() {
        let def: Vec<u16> = OsStr::new(default_name).encode_wide().collect();
        let n = def.len().min(file_buf.len() - 1);
        file_buf[..n].copy_from_slice(&def[..n]);
    }
    let def_ext = to_wide_null("t3pack");

    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.lpstrFilter = filter_w.as_ptr();
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as u32;
    ofn.lpstrDefExt = if save { def_ext.as_ptr() } else { ptr::null() };
    ofn.Flags = if save {
        OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR
    } else {
        OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR
    };

    let ok = unsafe {
        if save {
            GetSaveFileNameW(&mut ofn)
        } else {
            GetOpenFileNameW(&mut ofn)
        }
    };
    if ok == FALSE {
        return Ok(None);
    }
    let len = file_buf.iter().position(|&c| c == 0).unwrap_or(0);
    if len == 0 {
        return Ok(None);
    }
    Ok(Some(String::from_utf16_lossy(&file_buf[..len])))
}

fn parse_multi_file_buf(buf: &[u16]) -> Vec<String> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    while start < buf.len() {
        let Some(rel) = buf[start..].iter().position(|&c| c == 0) else {
            break;
        };
        if rel == 0 {
            break;
        }
        parts.push(String::from_utf16_lossy(&buf[start..start + rel]));
        start += rel + 1;
    }
    match parts.len() {
        0 => Vec::new(),
        1 => parts,
        _ => {
            let dir = PathBuf::from(&parts[0]);
            parts[1..]
                .iter()
                .map(|name| dir.join(name).to_string_lossy().into_owned())
                .collect()
        }
    }
}

pub fn pick_files_dialog(filter: &str) -> Res<Vec<String>> {
    let mut filter_w: Vec<u16> = OsStr::new(filter).encode_wide().collect();
    if !filter_w.ends_with(&[0]) {
        filter_w.push(0);
    }
    filter_w.push(0);

    let mut file_buf = vec![0u16; 131072];
    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.lpstrFilter = filter_w.as_ptr();
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as u32;
    ofn.Flags = OFN_ALLOWMULTISELECT
        | OFN_EXPLORER
        | OFN_FILEMUSTEXIST
        | OFN_PATHMUSTEXIST
        | OFN_NOCHANGEDIR;

    let ok = unsafe { GetOpenFileNameW(&mut ofn) };
    if ok == FALSE {
        return Ok(Vec::new());
    }
    Ok(parse_multi_file_buf(&file_buf))
}

pub fn pick_folder_dialog(title: &str) -> Res<Option<String>> {
    let title_w = to_wide_null(if title.trim().is_empty() {
        "选择导出文件夹"
    } else {
        title
    });
    let com_hr = unsafe { CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED as u32) };
    let mut bi: BROWSEINFOW = unsafe { std::mem::zeroed() };
    bi.lpszTitle = title_w.as_ptr();
    bi.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE | BIF_EDITBOX;
    let pidl = unsafe { SHBrowseForFolderW(&mut bi) };
    let mut result = None;
    if !pidl.is_null() {
        let mut path_buf = vec![0u16; 32768];
        let ok = unsafe { SHGetPathFromIDListW(pidl, path_buf.as_mut_ptr()) };
        unsafe {
            CoTaskMemFree(pidl as _);
        }
        if ok != FALSE {
            let len = path_buf.iter().position(|&c| c == 0).unwrap_or(0);
            if len > 0 {
                result = Some(String::from_utf16_lossy(&path_buf[..len]));
            }
        }
    }
    if com_hr >= 0 {
        unsafe {
            CoUninitialize();
        }
    }
    Ok(result)
}

pub fn process_exe_path(pid: u32) -> Option<PathBuf> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid) };
    if handle.is_null() {
        return None;
    }
    let mut buf = vec![0u16; 4096];
    let mut len = buf.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len) };
    unsafe {
        CloseHandle(handle);
    }
    if ok == FALSE || len == 0 {
        return None;
    }
    Some(PathBuf::from(String::from_utf16_lossy(
        &buf[..len as usize],
    )))
}

pub fn is_pid_matching_exe(pid: u32, expected_exe: &Path) -> bool {
    let Some(actual) = process_exe_path(pid) else {
        return false;
    };
    actual
        .to_string_lossy()
        .eq_ignore_ascii_case(&expected_exe.to_string_lossy())
}

pub fn terminate_pid(pid: u32, wait_ms: u32) -> bool {
    let handle = unsafe { OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, FALSE, pid) };
    if handle.is_null() {
        return false;
    }
    let ok = unsafe { TerminateProcess(handle, 0) != FALSE };
    if ok {
        unsafe {
            WaitForSingleObject(handle, wait_ms);
        }
    }
    unsafe {
        CloseHandle(handle);
    }
    ok
}

#[allow(dead_code)]
pub fn find_pids_by_exe_name(exe_name: &str) -> Vec<u32> {
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE || snap.is_null() {
        return Vec::new();
    }
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    let mut pids = Vec::new();
    let mut ok = unsafe { Process32FirstW(snap, &mut entry) };
    while ok != FALSE {
        let len = entry
            .szExeFile
            .iter()
            .take(MAX_PATH as usize)
            .position(|&c| c == 0)
            .unwrap_or(0);
        let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
        if name.eq_ignore_ascii_case(exe_name) {
            pids.push(entry.th32ProcessID);
        }
        ok = unsafe { Process32NextW(snap, &mut entry) };
    }
    unsafe {
        CloseHandle(snap);
    }
    pids
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_roundtrip_and_isolation() {
        let plain = b"{\"secret\":\"value-123\"}";
        let cipher = dpapi_protect(plain, "unit test").unwrap();
        assert_ne!(cipher, plain);
        assert!(!cipher.windows(9).any(|w| w == b"value-123"));
        let decoded = dpapi_unprotect(&cipher).unwrap();
        assert_eq!(decoded, plain);
        assert!(dpapi_unprotect(b"not-valid-dpapi").is_err());
    }

    #[test]
    fn current_process_exe_path_matches() {
        let pid = std::process::id();
        let current = std::env::current_exe().unwrap();
        assert!(is_pid_matching_exe(pid, &current));
    }

    #[test]
    fn parse_multi_file_buf_handles_single_and_multiple_files() {
        let encode = |items: &[&str]| -> Vec<u16> {
            let mut out = Vec::new();
            for s in items {
                out.extend(OsStr::new(s).encode_wide());
                out.push(0);
            }
            out.push(0);
            out
        };
        assert!(parse_multi_file_buf(&[0, 0]).is_empty());
        assert_eq!(
            parse_multi_file_buf(&encode(&[r"C:\creds\one.json"])),
            vec![r"C:\creds\one.json".to_owned()]
        );
        assert_eq!(
            parse_multi_file_buf(&encode(&[r"E:\creds", "a.json", "b.json"])),
            vec![r"E:\creds\a.json".to_owned(), r"E:\creds\b.json".to_owned()]
        );
        assert_eq!(
            parse_multi_file_buf(&encode(&[r"C:\", "root.json", "two.json"])),
            vec![r"C:\root.json".to_owned(), r"C:\two.json".to_owned()]
        );
    }
}
