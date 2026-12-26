//! Pure domain model for Therapon, the native Windows service manager.
//!
//! This crate contains no Win32 / registry / UI code: service states, start
//! types, filtering rules and the [`ServiceBackend`] boundary used by the UI.

/// Current state reported by the Windows Service Control Manager.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServiceStatus {
    Stopped,
    StartPending,
    StopPending,
    Running,
    ContinuePending,
    PausePending,
    Paused,
    Unknown(u32),
}

impl Default for ServiceStatus {
    fn default() -> Self {
        Self::Stopped
    }
}

impl ServiceStatus {
    pub fn from_raw(raw: u32) -> Self {
        match raw {
            1 => Self::Stopped,
            2 => Self::StartPending,
            3 => Self::StopPending,
            4 => Self::Running,
            5 => Self::ContinuePending,
            6 => Self::PausePending,
            7 => Self::Paused,
            other => Self::Unknown(other),
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Stopped => "已停止",
            Self::StartPending => "正在启动",
            Self::StopPending => "正在停止",
            Self::Running => "正在运行",
            Self::ContinuePending => "正在继续",
            Self::PausePending => "正在暂停",
            Self::Paused => "已暂停",
            Self::Unknown(_) => "未知状态",
        }
    }

    pub fn is_running(&self) -> bool {
        matches!(self, Self::Running)
    }

    pub fn is_stopped(&self) -> bool {
        matches!(self, Self::Stopped)
    }

    pub fn is_paused(&self) -> bool {
        matches!(self, Self::Paused)
    }

    pub fn is_pending(&self) -> bool {
        matches!(
            self,
            Self::StartPending | Self::StopPending | Self::PausePending | Self::ContinuePending
        )
    }
}

/// Service start type (with Windows 11 "Automatic (Delayed Start)" folded in).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartType {
    Boot,
    System,
    Auto,
    AutoDelayed,
    Demand,
    Disabled,
    Unknown(u32),
}

impl Default for StartType {
    fn default() -> Self {
        Self::Demand
    }
}

impl StartType {
    pub fn from_raw(raw: u32, delayed: bool) -> Self {
        match raw {
            0 => Self::Boot,
            1 => Self::System,
            2 if delayed => Self::AutoDelayed,
            2 => Self::Auto,
            3 => Self::Demand,
            4 => Self::Disabled,
            other => Self::Unknown(other),
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Boot => "引导启动",
            Self::System => "系统启动",
            Self::Auto => "自动",
            Self::AutoDelayed => "自动（延迟启动）",
            Self::Demand => "手动",
            Self::Disabled => "禁用",
            Self::Unknown(_) => "未知",
        }
    }

    pub fn short_label(&self) -> &'static str {
        match self {
            Self::Boot => "引导",
            Self::System => "系统",
            Self::Auto => "自动",
            Self::AutoDelayed => "延迟自动",
            Self::Demand => "手动",
            Self::Disabled => "禁用",
            Self::Unknown(_) => "未知",
        }
    }

    /// Start type code passed to `ChangeServiceConfigW`.
    pub fn config_code(&self) -> Option<u32> {
        match self {
            Self::Boot => Some(0),
            Self::System => Some(1),
            Self::Auto | Self::AutoDelayed => Some(2),
            Self::Demand => Some(3),
            Self::Disabled => Some(4),
            Self::Unknown(_) => None,
        }
    }

    pub fn delayed(&self) -> bool {
        matches!(self, Self::AutoDelayed)
    }

    /// Options shown in the startup-type dropdown.
    pub fn configurable_options() -> [StartType; 4] {
        [
            StartType::Auto,
            StartType::AutoDelayed,
            StartType::Demand,
            StartType::Disabled,
        ]
    }
}

/// One row in the service list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceInfo {
    pub name: String,
    pub display_name: String,
    pub description: String,
    pub status: ServiceStatus,
    pub start_type: StartType,
    pub account: String,
    pub binary_path: String,
    pub pid: u32,
}

/// Detailed information loaded when a service is selected.
#[derive(Clone, Debug, Default)]
pub struct ServiceDetail {
    pub description: String,
    pub account: String,
    pub binary_path: String,
    pub dependencies: Vec<String>,
    pub dependents: Vec<String>,
    pub error_control: String,
    pub pid: u32,
    pub status: ServiceStatus,
    pub start_type: StartType,
}

/// Mutating control actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlAction {
    Start,
    Stop,
    Restart,
    Pause,
    Continue,
}

impl ControlAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::Start => "启动",
            Self::Stop => "停止",
            Self::Restart => "重启",
            Self::Pause => "暂停",
            Self::Continue => "继续",
        }
    }

    pub fn verb_phrase(self) -> &'static str {
        match self {
            Self::Start => "启动服务",
            Self::Stop => "停止服务",
            Self::Restart => "重启服务",
            Self::Pause => "暂停服务",
            Self::Continue => "继续运行服务",
        }
    }

    /// Whether dependent services are also affected by this action.
    pub fn affects_dependents(self) -> bool {
        matches!(self, Self::Stop | Self::Restart)
    }
}

/// Quick filters shown as chips above the service list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    All,
    Running,
    Stopped,
    Auto,
    Disabled,
}

impl Filter {
    pub const ALL: [Filter; 5] = [
        Filter::All,
        Filter::Running,
        Filter::Stopped,
        Filter::Auto,
        Filter::Disabled,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Running => "正在运行",
            Self::Stopped => "已停止",
            Self::Auto => "自动启动",
            Self::Disabled => "已禁用",
        }
    }

    pub fn matches(self, service: &ServiceInfo) -> bool {
        match self {
            Self::All => true,
            Self::Running => service.status.is_running(),
            Self::Stopped => service.status.is_stopped(),
            Self::Auto => matches!(
                service.start_type,
                StartType::Auto | StartType::AutoDelayed
            ),
            Self::Disabled => matches!(service.start_type, StartType::Disabled),
        }
    }
}

/// Filter service list by quick filter and whitespace-separated search terms.
/// All search terms must match at least one of display name, service name,
/// description, account or binary path.
pub fn filter_services<'a>(
    services: &'a [ServiceInfo],
    query: &str,
    filter: Filter,
) -> Vec<&'a ServiceInfo> {
    let terms: Vec<String> = query
        .split_whitespace()
        .map(|term| term.to_lowercase())
        .collect();
    services
        .iter()
        .filter(|service| filter.matches(service))
        .filter(|service| {
            if terms.is_empty() {
                return true;
            }
            let display = service.display_name.to_lowercase();
            let name = service.name.to_lowercase();
            let description = service.description.to_lowercase();
            let account = service.account.to_lowercase();
            let binary = service.binary_path.to_lowercase();
            terms.iter().all(|term| {
                display.contains(term)
                    || name.contains(term)
                    || description.contains(term)
                    || account.contains(term)
                    || binary.contains(term)
            })
        })
        .collect()
}

/// Boundary between the UI and the Windows Service Control Manager.
pub trait ServiceBackend: Send + Sync {
    fn list_services(&self) -> Result<Vec<ServiceInfo>, String>;
    fn detail(&self, name: &str) -> Result<ServiceDetail, String>;
    fn dependents(&self, name: &str) -> Result<Vec<String>, String>;
    fn control(&self, name: &str, action: ControlAction) -> Result<(), String>;
    fn set_start_type(&self, name: &str, start_type: StartType) -> Result<(), String>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(name: &str, display: &str, status: ServiceStatus, start: StartType) -> ServiceInfo {
        ServiceInfo {
            name: name.to_owned(),
            display_name: display.to_owned(),
            description: format!("{display} 的描述"),
            status,
            start_type: start,
            account: "LocalSystem".to_owned(),
            binary_path: r"C:\Windows\System32\svchost.exe -k netsvcs".to_owned(),
            pid: 1000,
        }
    }

    #[test]
    fn start_type_maps_delayed_auto_and_codes() {
        assert_eq!(StartType::from_raw(2, true), StartType::AutoDelayed);
        assert_eq!(StartType::from_raw(2, false), StartType::Auto);
        assert_eq!(StartType::AutoDelayed.config_code(), Some(2));
        assert!(StartType::AutoDelayed.delayed());
        assert!(!StartType::Auto.delayed());
        assert_eq!(StartType::Disabled.config_code(), Some(4));
    }

    #[test]
    fn status_helpers_classify_states() {
        assert!(ServiceStatus::from_raw(4).is_running());
        assert!(ServiceStatus::from_raw(1).is_stopped());
        assert!(ServiceStatus::from_raw(2).is_pending());
        assert!(ServiceStatus::from_raw(7).is_paused());
        assert!(matches!(ServiceStatus::from_raw(99), ServiceStatus::Unknown(99)));
    }

    #[test]
    fn filter_matches_quick_filter_and_all_terms() {
        let services = vec![
            sample("wuauserv", "Windows Update", ServiceStatus::Running, StartType::Demand),
            sample("Spooler", "Print Spooler", ServiceStatus::Stopped, StartType::Auto),
            sample("DiagTrack", "Connected User Experiences and Telemetry", ServiceStatus::Running, StartType::Disabled),
        ];
        let all = filter_services(&services, "", Filter::All);
        assert_eq!(all.len(), 3);

        let running = filter_services(&services, "", Filter::Running);
        assert_eq!(running.len(), 2);

        let auto = filter_services(&services, "", Filter::Auto);
        assert_eq!(auto.len(), 1);
        assert_eq!(auto[0].name, "Spooler");

        let disabled = filter_services(&services, "", Filter::Disabled);
        assert_eq!(disabled.len(), 1);

        let by_name = filter_services(&services, "spooler", Filter::All);
        assert_eq!(by_name.len(), 1);
        assert_eq!(by_name[0].name, "Spooler");

        let by_multi_term = filter_services(&services, "windows update", Filter::All);
        assert_eq!(by_multi_term.len(), 1);
        assert_eq!(by_multi_term[0].name, "wuauserv");

        let by_display_and_desc = filter_services(&services, "spooler 的描述", Filter::All);
        assert_eq!(by_display_and_desc.len(), 1);

        let none = filter_services(&services, "windows printer", Filter::All);
        assert!(none.is_empty());
    }
}