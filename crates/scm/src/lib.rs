//! Windows Service Control Manager backend (pure Win32 SCM API).

use std::ffi::c_void;

use therapon_core::{
    ControlAction, ServiceBackend, ServiceDetail, ServiceInfo, ServiceStatus, StartType,
};
use windows::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
use windows::Win32::System::Services::{
    ChangeServiceConfig2W, ChangeServiceConfigW, CloseServiceHandle, ControlService,
    EnumDependentServicesW, EnumServicesStatusExW, OpenSCManagerW, OpenServiceW,
    QueryServiceConfig2W, QueryServiceConfigW, QueryServiceStatusEx, StartServiceW,
    ENUM_SERVICE_STATUSW, ENUM_SERVICE_STATUS_PROCESSW, ENUM_SERVICE_TYPE, QUERY_SERVICE_CONFIGW,
    SC_ENUM_PROCESS_INFO, SC_MANAGER_CONNECT, SC_MANAGER_ENUMERATE_SERVICE, SC_STATUS_PROCESS_INFO,
    SERVICE_AUTO_START, SERVICE_CHANGE_CONFIG, SERVICE_CONFIG_DELAYED_AUTO_START_INFO,
    SERVICE_CONFIG_DESCRIPTION, SERVICE_CONTROL_CONTINUE, SERVICE_CONTROL_PAUSE,
    SERVICE_CONTROL_STOP, SERVICE_DELAYED_AUTO_START_INFO, SERVICE_DESCRIPTIONW, SERVICE_ERROR,
    SERVICE_NO_CHANGE, SERVICE_PAUSE_CONTINUE, SERVICE_PAUSED, SERVICE_QUERY_CONFIG,
    SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START, SERVICE_STATUS, SERVICE_STATUS_PROCESS,
    SERVICE_STATE_ALL, SERVICE_STOP, SERVICE_STOPPED, SERVICE_WIN32,
};
use windows::core::{BOOL, PCWSTR, PWSTR};

/// Zero-sized Windows SCM backend; every call opens a short-lived handle.
#[derive(Clone, Copy, Debug, Default)]
pub struct ScmBackend;

struct ScHandle(windows::Win32::System::Services::SC_HANDLE);

impl Drop for ScHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseServiceHandle(self.0);
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn pwstr_to_string(pointer: PWSTR) -> String {
    if pointer.is_null() {
        return String::new();
    }
    unsafe { pointer.to_string().unwrap_or_default() }
}

fn open_scm() -> Result<ScHandle, String> {
    unsafe {
        OpenSCManagerW(
            PCWSTR::null(),
            PCWSTR::null(),
            SC_MANAGER_CONNECT | SC_MANAGER_ENUMERATE_SERVICE,
        )
    }
    .map(ScHandle)
    .map_err(|e| format!("无法连接服务控制管理器：{e}"))
}

fn open_service(scm: &ScHandle, name: &str, access: u32) -> Result<ScHandle, String> {
    let wide_name = wide(name);
    unsafe { OpenServiceW(scm.0, PCWSTR(wide_name.as_ptr()), access) }
        .map(ScHandle)
        .map_err(|e| format!("打开服务“{name}”失败：{e}"))
}

struct OwnedServiceConfig {
    display_name: String,
    start_type_raw: u32,
    error_control: String,
    binary_path: String,
    account: String,
    dependencies: Vec<String>,
}

fn query_config(service: &ScHandle) -> Result<OwnedServiceConfig, String> {
    // Probe the required size first (same two-phase pattern SCM recommends
    // for EnumServicesStatusExW; a blind oversized buffer can fail with
    // RPC_X_BAD_STUB_DATA on some Windows builds).
    let mut needed = 0u32;
    let probe = unsafe { QueryServiceConfigW(service.0, None, 0, &mut needed) };
    if needed == 0 {
        return Err(match probe {
            Err(error) => format!("读取服务配置失败：{error}"),
            Ok(()) => "读取服务配置失败：返回空配置".to_owned(),
        });
    }
    let mut buffer: Vec<u64> = vec![0; (needed as usize).div_ceil(8) + 16];
    let mut needed2 = 0u32;
    let byte_len = (buffer.len() * 8) as u32;
    unsafe {
        QueryServiceConfigW(
            service.0,
            Some(buffer.as_mut_ptr() as *mut QUERY_SERVICE_CONFIGW),
            byte_len,
            &mut needed2,
        )
    }
    .map_err(|e| format!("读取服务配置失败：{e}"))?;
    // Convert every pointer field into owned Strings *before* `buffer` drops.
    let config = unsafe { *(buffer.as_ptr() as *const QUERY_SERVICE_CONFIGW) };
    Ok(OwnedServiceConfig {
        display_name: pwstr_to_string(config.lpDisplayName),
        start_type_raw: config.dwStartType.0,
        error_control: error_control_label(config.dwErrorControl),
        binary_path: pwstr_to_string(config.lpBinaryPathName),
        account: pwstr_to_string(config.lpServiceStartName),
        dependencies: parse_multi_string(config.lpDependencies),
    })
}

fn query_description(service: &ScHandle) -> String {
    let mut buffer: Vec<u64> = vec![0; 256];
    for _ in 0..4 {
        let mut needed = 0u32;
        let byte_len = buffer.len() * 8;
        let mut slice = unsafe {
            std::slice::from_raw_parts_mut(buffer.as_mut_ptr() as *mut u8, byte_len)
        };
        match unsafe {
            QueryServiceConfig2W(
                service.0,
                SERVICE_CONFIG_DESCRIPTION,
                Some(&mut slice),
                &mut needed,
            )
        } {
            Ok(()) => {
                let desc = unsafe { *(buffer.as_ptr() as *const SERVICE_DESCRIPTIONW) };
                return pwstr_to_string(desc.lpDescription);
            }
            Err(error) => {
                if error.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult()
                    && needed as usize > byte_len
                {
                    buffer = vec![0; (needed as usize).div_ceil(8) + 8];
                    continue;
                }
                return String::new();
            }
        }
    }
    String::new()
}

fn query_delayed_auto(service: &ScHandle) -> bool {
    let mut info = SERVICE_DELAYED_AUTO_START_INFO::default();
    let ok = unsafe {
        QueryServiceConfig2W(
            service.0,
            SERVICE_CONFIG_DELAYED_AUTO_START_INFO,
            Some(std::slice::from_raw_parts_mut(
                &mut info as *mut SERVICE_DELAYED_AUTO_START_INFO as *mut u8,
                std::mem::size_of::<SERVICE_DELAYED_AUTO_START_INFO>(),
            )),
            &mut 0u32,
        )
    };
    ok.is_ok() && info.fDelayedAutostart.as_bool()
}

fn parse_multi_string(pointer: PWSTR) -> Vec<String> {
    if pointer.is_null() {
        return Vec::new();
    }
    let mut result = Vec::new();
    unsafe {
        let mut cursor = pointer.0;
        loop {
            if *cursor == 0 {
                break;
            }
            let mut len = 0usize;
            while *cursor.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(cursor, len);
            let text = String::from_utf16_lossy(slice).trim().to_owned();
            if !text.is_empty() && !text.starts_with('+') {
                result.push(text);
            }
            cursor = cursor.add(len + 1);
        }
    }
    result
}

fn error_control_label(value: SERVICE_ERROR) -> String {
    match value.0 {
        0 => "忽略".to_owned(),
        1 => "普通".to_owned(),
        2 => "严重".to_owned(),
        3 => "关键".to_owned(),
        other => format!("未知({other})"),
    }
}

fn query_status_process(service: &ScHandle) -> Result<SERVICE_STATUS_PROCESS, String> {
    let mut status = SERVICE_STATUS_PROCESS::default();
    let mut needed = 0u32;
    let mut slice = unsafe {
        std::slice::from_raw_parts_mut(
            &mut status as *mut SERVICE_STATUS_PROCESS as *mut u8,
            std::mem::size_of::<SERVICE_STATUS_PROCESS>(),
        )
    };
    unsafe {
        QueryServiceStatusEx(service.0, SC_STATUS_PROCESS_INFO, Some(&mut slice), &mut needed)
    }
    .map_err(|e| format!("查询服务状态失败：{e}"))?;
    Ok(status)
}

fn dependents_of(scm: &ScHandle, name: &str) -> Result<Vec<String>, String> {
    let service = open_service(scm, name, SERVICE_QUERY_CONFIG | SERVICE_QUERY_STATUS)?;
    let mut needed = 0u32;
    let mut returned = 0u32;
    let first = unsafe {
        EnumDependentServicesW(
            service.0,
            SERVICE_STATE_ALL,
            None,
            0,
            &mut needed,
            &mut returned,
        )
    };
    if first.is_ok() && needed == 0 {
        return Ok(Vec::new());
    }
    if needed == 0 {
        return Ok(Vec::new());
    }
    let mut buffer: Vec<u64> = vec![0; (needed as usize).div_ceil(8) + 8];
    let mut needed2 = 0u32;
    let mut returned2 = 0u32;
    let result = unsafe {
        EnumDependentServicesW(
            service.0,
            SERVICE_STATE_ALL,
            Some(buffer.as_mut_ptr() as *mut ENUM_SERVICE_STATUSW),
            (buffer.len() * 8) as u32,
            &mut needed2,
            &mut returned2,
        )
    };
    if result.is_err() && returned2 == 0 {
        // Services with no dependents can return ERROR_MORE_DATA or an empty set.
        return Ok(Vec::new());
    }
    let entries = unsafe {
        std::slice::from_raw_parts(buffer.as_ptr() as *const ENUM_SERVICE_STATUSW, returned2 as usize)
    };
    Ok(entries
        .iter()
        .map(|entry| pwstr_to_string(entry.lpServiceName))
        .filter(|name| !name.is_empty())
        .collect())
}

fn wait_for_state(service: &ScHandle, desired: u32, timeout_ms: u64) -> Result<(), String> {
    let start = std::time::Instant::now();
    loop {
        let status = query_status_process(service)?;
        if status.dwCurrentState.0 == desired {
            return Ok(());
        }
        if start.elapsed().as_millis() as u64 >= timeout_ms {
            return Err(format!(
                "等待服务状态超时（当前：{}）",
                ServiceStatus::from_raw(status.dwCurrentState.0).label()
            ));
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
}

impl ServiceBackend for ScmBackend {
    fn list_services(&self) -> Result<Vec<ServiceInfo>, String> {
        let scm = open_scm()?;
        let mut needed = 0u32;
        let mut returned = 0u32;
        // First call asks SCM for the required buffer size.
        let probe = unsafe {
            EnumServicesStatusExW(
                scm.0,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_STATE_ALL,
                None,
                &mut needed,
                &mut returned,
                None,
                PCWSTR::null(),
            )
        };
        if needed == 0 {
            if let Err(error) = probe {
                return Err(format!("枚举服务失败（探测缓冲区）：{error}"));
            }
            return Ok(Vec::new());
        }
        let mut buffer: Vec<u64> = vec![0; (needed as usize).div_ceil(8) + 64];
        let len = (buffer.len() * 8) as u32;
        let slice = unsafe {
            std::slice::from_raw_parts_mut(buffer.as_mut_ptr() as *mut u8, len as usize)
        };
        let second = unsafe {
            EnumServicesStatusExW(
                scm.0,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_STATE_ALL,
                Some(slice),
                &mut needed,
                &mut returned,
                None,
                PCWSTR::null(),
            )
        };
        if let Err(error) = second {
            return Err(format!("枚举服务失败：{error}（需要 {needed} 字节）"));
        }

        let entries = unsafe {
            std::slice::from_raw_parts(
                buffer.as_ptr() as *const ENUM_SERVICE_STATUS_PROCESSW,
                returned as usize,
            )
        };

        let mut services = Vec::with_capacity(entries.len());
        for entry in entries {
            let name = pwstr_to_string(entry.lpServiceName);
            let display_from_enum = pwstr_to_string(entry.lpDisplayName);
            if name.is_empty() {
                continue;
            }
            let status = ServiceStatus::from_raw(entry.ServiceStatusProcess.dwCurrentState.0);
            let pid = entry.ServiceStatusProcess.dwProcessId;
            let (display_name, description, start_type, account, binary_path) =
                match open_service(&scm, &name, SERVICE_QUERY_CONFIG | SERVICE_QUERY_STATUS) {
                    Ok(service) => match query_config(&service) {
                        Ok(config) => {
                            let display = if config.display_name.trim().is_empty() {
                                display_from_enum.clone()
                            } else {
                                config.display_name
                            };
                            let raw_start = config.start_type_raw;
                            let start_type = if raw_start == SERVICE_AUTO_START.0 {
                                StartType::from_raw(raw_start, query_delayed_auto(&service))
                            } else {
                                StartType::from_raw(raw_start, false)
                            };
                            (
                                display,
                                query_description(&service),
                                start_type,
                                config.account,
                                config.binary_path,
                            )
                        }
                        Err(_) => (
                            display_from_enum.clone(),
                            String::new(),
                            StartType::Unknown(u32::MAX),
                            String::new(),
                            String::new(),
                        ),
                    },
                    Err(_) => (
                        display_from_enum.clone(),
                        String::new(),
                        StartType::Unknown(u32::MAX),
                        String::new(),
                        String::new(),
                    ),
                };
            services.push(ServiceInfo {
                name,
                display_name: if display_name.trim().is_empty() {
                    display_from_enum
                } else {
                    display_name
                },
                description,
                status,
                start_type,
                account,
                binary_path,
                pid,
            });
        }
        services.sort_by(|a, b| {
            a.display_name
                .to_lowercase()
                .cmp(&b.display_name.to_lowercase())
                .then_with(|| a.name.cmp(&b.name))
        });
        Ok(services)
    }

    fn detail(&self, name: &str) -> Result<ServiceDetail, String> {
        let scm = open_scm()?;
        let service = open_service(&scm, name, SERVICE_QUERY_CONFIG | SERVICE_QUERY_STATUS)?;
        let config = query_config(&service)?;
        let delayed = query_delayed_auto(&service);
        let start_type = StartType::from_raw(config.start_type_raw, delayed);
        let status_process = query_status_process(&service)?;
        let dependencies = config.dependencies;
        let dependents = dependents_of(&scm, name).unwrap_or_default();
        Ok(ServiceDetail {
            description: query_description(&service),
            account: config.account,
            binary_path: config.binary_path,
            dependencies,
            dependents,
            error_control: config.error_control,
            pid: status_process.dwProcessId,
            status: ServiceStatus::from_raw(status_process.dwCurrentState.0),
            start_type,
        })
    }

    fn dependents(&self, name: &str) -> Result<Vec<String>, String> {
        let scm = open_scm()?;
        dependents_of(&scm, name)
    }

    fn control(&self, name: &str, action: ControlAction) -> Result<(), String> {
        let scm = open_scm()?;
        match action {
            ControlAction::Start => {
                let service = open_service(&scm, name, SERVICE_START | SERVICE_QUERY_STATUS)?;
                unsafe { StartServiceW(service.0, None) }
                    .map_err(|e| format!("启动服务失败：{e}"))?;
                wait_for_state(&service, SERVICE_RUNNING.0, 12_000)
            }
            ControlAction::Stop => {
                let service = open_service(&scm, name, SERVICE_STOP | SERVICE_QUERY_STATUS)?;
                let current = query_status_process(&service)?;
                if current.dwCurrentState.0 == SERVICE_STOPPED.0 {
                    return Ok(());
                }
                let mut status = SERVICE_STATUS::default();
                unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &mut status) }
                    .map_err(|e| format!("停止服务失败：{e}"))?;
                wait_for_state(&service, SERVICE_STOPPED.0, 15_000)
            }
            ControlAction::Pause => {
                let service =
                    open_service(&scm, name, SERVICE_PAUSE_CONTINUE | SERVICE_QUERY_STATUS)?;
                let mut status = SERVICE_STATUS::default();
                unsafe { ControlService(service.0, SERVICE_CONTROL_PAUSE, &mut status) }
                    .map_err(|e| format!("暂停服务失败：{e}"))?;
                wait_for_state(&service, SERVICE_PAUSED.0, 10_000)
            }
            ControlAction::Continue => {
                let service =
                    open_service(&scm, name, SERVICE_PAUSE_CONTINUE | SERVICE_QUERY_STATUS)?;
                let mut status = SERVICE_STATUS::default();
                unsafe { ControlService(service.0, SERVICE_CONTROL_CONTINUE, &mut status) }
                    .map_err(|e| format!("继续运行服务失败：{e}"))?;
                wait_for_state(&service, SERVICE_RUNNING.0, 10_000)
            }
            ControlAction::Restart => {
                let service = open_service(
                    &scm,
                    name,
                    SERVICE_STOP | SERVICE_START | SERVICE_QUERY_STATUS,
                )?;
                let current = query_status_process(&service)?;
                if current.dwCurrentState.0 != SERVICE_STOPPED.0 {
                    let mut status = SERVICE_STATUS::default();
                    unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &mut status) }
                        .map_err(|e| format!("停止服务失败：{e}"))?;
                    wait_for_state(&service, SERVICE_STOPPED.0, 15_000)?;
                }
                unsafe { StartServiceW(service.0, None) }
                    .map_err(|e| format!("重新启动服务失败：{e}"))?;
                wait_for_state(&service, SERVICE_RUNNING.0, 12_000)
            }
        }
    }

    fn set_start_type(&self, name: &str, start_type: StartType) -> Result<(), String> {
        let code = start_type
            .config_code()
            .ok_or_else(|| "该启动类型不可修改".to_owned())?;
        let scm = open_scm()?;
        let service = open_service(&scm, name, SERVICE_CHANGE_CONFIG)?;
        let delayed = SERVICE_DELAYED_AUTO_START_INFO {
            fDelayedAutostart: BOOL::from(start_type.delayed()),
        };
        let start = windows::Win32::System::Services::SERVICE_START_TYPE(code);
        unsafe {
            ChangeServiceConfigW(
                service.0,
                ENUM_SERVICE_TYPE(SERVICE_NO_CHANGE),
                start,
                SERVICE_ERROR(SERVICE_NO_CHANGE),
                PCWSTR::null(),
                PCWSTR::null(),
                None,
                PCWSTR::null(),
                PCWSTR::null(),
                PCWSTR::null(),
                PCWSTR::null(),
            )
        }
        .map_err(|e| format!("修改启动类型失败：{e}"))?;
        unsafe {
            ChangeServiceConfig2W(
                service.0,
                SERVICE_CONFIG_DELAYED_AUTO_START_INFO,
                Some(&delayed as *const SERVICE_DELAYED_AUTO_START_INFO as *const c_void),
            )
        }
        .map_err(|e| format!("设置延迟启动标志失败：{e}"))?;
        Ok(())
    }
}