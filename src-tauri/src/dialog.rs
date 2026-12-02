//! 最小化的系统集成：原生「打开文件」对话框、在资源管理器中定位、用默认程序打开。
//!
//! 不用 `tauri-plugin-dialog` / `rfd`：只为三个小功能加插件依赖不值，
//! 这里直接用已经在依赖树里的 `windows` crate（IFileOpenDialog + ShellExecuteW）。

use std::path::Path;

#[cfg(windows)]
pub fn pick_files() -> Result<Vec<String>, String> {
    show_dialog(false)
}

/// 选一个文件夹（接入目录用）
#[cfg(windows)]
pub fn pick_folder() -> Result<Option<String>, String> {
    Ok(show_dialog(true)?.into_iter().next())
}

#[cfg(windows)]
fn show_dialog(choose_folders: bool) -> Result<Vec<String>, String> {
    use windows::core::PWSTR;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    };
    use windows::Win32::UI::Shell::{
        FileOpenDialog, IFileOpenDialog, IShellItem, FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST,
        FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
    };

    /// COM 的 ERROR_CANCELLED（用户按了取消，不是错误）
    const ERROR_CANCELLED: u32 = 0x8007_04C7;

    fn pwstr_to_string(p: PWSTR) -> String {
        if p.0.is_null() {
            return String::new();
        }
        let mut len = 0usize;
        unsafe {
            while *p.0.add(len) != 0 {
                len += 1;
            }
            String::from_utf16_lossy(std::slice::from_raw_parts(p.0, len))
        }
    }

    unsafe {
        // 文件对话框需要 STA；已经初始化过会返回 S_FALSE，忽略即可
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| format!("打开文件对话框失败：{e}"))?;
        let opts = dialog.GetOptions().map_err(|e| e.to_string())?;
        let mut want = opts | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST;
        if choose_folders {
            want |= FOS_PICKFOLDERS;
        } else {
            want |= FOS_ALLOWMULTISELECT | FOS_FILEMUSTEXIST;
        }
        dialog.SetOptions(want).map_err(|e| e.to_string())?;
        if let Err(e) = dialog.Show(None) {
            if (e.code().0 as u32) == ERROR_CANCELLED {
                return Ok(Vec::new());
            }
            return Err(format!("文件对话框出错：{e}"));
        }
        let items = dialog.GetResults().map_err(|e| e.to_string())?;
        let count = items.GetCount().map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for i in 0..count {
            let item: IShellItem = items.GetItemAt(i).map_err(|e| e.to_string())?;
            let name = item
                .GetDisplayName(SIGDN_FILESYSPATH)
                .map_err(|e| e.to_string())?;
            let s = pwstr_to_string(name);
            CoTaskMemFree(Some(name.0 as *const core::ffi::c_void));
            if !s.is_empty() {
                out.push(s);
            }
        }
        Ok(out)
    }
}

#[cfg(not(windows))]
pub fn pick_folder() -> Result<Option<String>, String> {
    Err("当前平台暂不支持系统文件夹对话框".into())
}

#[cfg(not(windows))]
pub fn pick_files() -> Result<Vec<String>, String> {
    Err("当前平台暂不支持系统文件对话框，把文件拖进来即可".into())
}

#[cfg(windows)]
pub fn open_default(p: &Path) -> Result<(), String> {
    use windows::core::HSTRING;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let op = HSTRING::from("open");
    let file = HSTRING::from(p.as_os_str());
    let r = unsafe { ShellExecuteW(None, &op, &file, None, None, SW_SHOWNORMAL) };
    // ShellExecuteW 约定：返回值 > 32 才算成功
    if r.0 as isize > 32 {
        Ok(())
    } else {
        Err(format!("系统打不开这个文件（ShellExecute={}）", r.0 as isize))
    }
}

#[cfg(not(windows))]
pub fn open_default(p: &Path) -> Result<(), String> {
    let cmd = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    std::process::Command::new(cmd)
        .arg(p)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// 用系统默认浏览器（或邮件程序）打开一个链接。地址必须先过 `preview::external_url`。
#[cfg(windows)]
pub fn open_url(url: &str) -> Result<(), String> {
    use windows::core::HSTRING;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let op = HSTRING::from("open");
    let target = HSTRING::from(url);
    let r = unsafe { ShellExecuteW(None, &op, &target, None, None, SW_SHOWNORMAL) };
    if r.0 as isize > 32 {
        Ok(())
    } else {
        Err(format!("系统没能打开这个链接（ShellExecute={}）", r.0 as isize))
    }
}

#[cfg(not(windows))]
pub fn open_url(url: &str) -> Result<(), String> {
    let cmd = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    std::process::Command::new(cmd)
        .arg(url)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// 在文件管理器里定位（Windows: explorer /select）
pub fn reveal(p: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        std::process::Command::new("explorer.exe")
            .arg(format!("/select,{}", p.display()))
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("无法打开资源管理器：{e}"))
    }
    #[cfg(not(windows))]
    {
        let _ = p;
        Err("当前平台暂不支持定位文件".into())
    }
}
