//! What a tool may ask to do, and the words a member is shown for it.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Permission {
    #[serde(rename = "net.dns")]
    NetDns,
    #[serde(rename = "net.tcp")]
    NetTcp,
    /// Many ports of one host, quickly. Only together with `net.tcp`.
    #[serde(rename = "net.scan")]
    NetScan,
    #[serde(rename = "net.http")]
    NetHttp,
    #[serde(rename = "net.private")]
    NetPrivate,
    #[serde(rename = "notifications")]
    Notifications,
    #[serde(rename = "monitors")]
    Monitors,
    #[serde(rename = "files.save")]
    FilesSave,
    /// The tool's own native program. Exactly when the manifest has `engine`.
    #[serde(rename = "engine")]
    Engine,
    #[serde(rename = "hosted.monitors")]
    HostedMonitors,
}

/// A permission with the words the member is shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PermissionInfo {
    pub id: Permission,
    pub title: &'static str,
    pub description: &'static str,
}

impl Permission {
    pub fn info(self) -> PermissionInfo {
        let (title, description) = match self {
            Self::NetDns => ("Look up names", "Resolve host names to addresses."),
            Self::NetTcp => (
                "Connect to servers",
                "Open TCP connections to addresses on the internet.",
            ),
            Self::NetScan => (
                "Scan ports",
                "Try many ports of a server quickly: up to 200 connections a second, and up to \
                 65,535 ports in one scan.",
            ),
            Self::NetHttp => (
                "Make web requests",
                "Send HTTP and HTTPS requests to addresses on the internet.",
            ),
            Self::NetPrivate => (
                "Reach your local network",
                "Lets its network permissions also reach this computer and devices on your \
                 local network.",
            ),
            Self::Notifications => ("Raise alerts", "Show alerts on this computer."),
            Self::Monitors => (
                "Run scheduled checks",
                "Check targets on a schedule while TekWorks Central is running, even with the tool \
                 closed, and alert you when one stops or resumes answering.",
            ),
            Self::FilesSave => (
                "Save files",
                "Offer a file for you to save. You choose where in a system dialog.",
            ),
            Self::Engine => (
                "Run a program on this computer, outside the sandbox",
                "Installs and runs this tool's own program, which is not sandboxed: it can do \
                 what you can do on this computer, its files and network included. Installing the \
                 tool means trusting that program.",
            ),
            Self::HostedMonitors => (
                "Create hosted monitors",
                "Create monitors that TekWorks' servers run for you, and see, change or delete \
                 the hosted monitors on your account. Their targets and what is sent to them go \
                 to TekWorks.",
            ),
        };

        PermissionInfo {
            id: self,
            title,
            description,
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        serde_json::from_value(serde_json::Value::String(id.to_string())).ok()
    }
}

pub fn describe<'a>(permissions: impl IntoIterator<Item = &'a Permission>) -> Vec<PermissionInfo> {
    permissions.into_iter().map(|p| p.info()).collect()
}
