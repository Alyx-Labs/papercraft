//! Client-server version and protocol compatibility evaluation for PaperCraft sync.

use std::cmp::Ordering;
use std::fmt;

use crate::{MIN_COMPATIBLE_SERVER_VERSION, PROTOCOL_VERSION, ServerInfoResponse};

const MAX_VERSION_LEN: usize = 128;
const MAX_DISPLAY_VERSION_LEN: usize = 64;

/// Evaluates whether a `papercraft-server` instance is safe to sync with this client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServerCompatibilityStatus {
    /// Protocol and server SemVer satisfy all compatibility requirements.
    Compatible {
        server_version: String,
        server_protocol: u32,
    },
    /// Protocol matches and `server_version >= MIN_COMPATIBLE_SERVER_VERSION`,
    /// but the server lags behind this client release. Sync remains enabled.
    ServerUpdateRecommended {
        server_version: String,
        client_version: String,
        server_protocol: u32,
    },
    /// Server protocol version is older than the client's `PROTOCOL_VERSION`. Sync is blocked.
    ServerProtocolOutdated {
        server_version: String,
        server_protocol: u32,
        client_protocol: u32,
    },
    /// Server protocol version is newer than the client's `PROTOCOL_VERSION`. Sync is blocked.
    ClientProtocolOutdated {
        server_version: String,
        server_protocol: u32,
        client_protocol: u32,
    },
    /// Protocol matches, but the server SemVer is below `MIN_COMPATIBLE_SERVER_VERSION`. Sync is blocked.
    ServerVersionUnsupported {
        server_version: String,
        min_server_version: String,
        server_protocol: u32,
    },
}

impl ServerCompatibilityStatus {
    /// Evaluates compatibility for a `/api/v1/health` payload against `client_version`,
    /// [`PROTOCOL_VERSION`], and [`MIN_COMPATIBLE_SERVER_VERSION`].
    #[must_use]
    pub fn evaluate(info: &ServerInfoResponse, client_version: &str) -> Self {
        Self::evaluate_with_requirements(
            &info.version,
            info.protocol_version,
            client_version,
            PROTOCOL_VERSION,
            MIN_COMPATIBLE_SERVER_VERSION,
        )
    }

    /// Evaluates compatibility with explicit version and protocol requirements.
    #[must_use]
    pub fn evaluate_with_requirements(
        server_version: &str,
        server_protocol: u32,
        client_version: &str,
        client_protocol: u32,
        min_server_version: &str,
    ) -> Self {
        let clean_server = sanitize_version_display(server_version);
        let clean_client = sanitize_version_display(client_version);
        let clean_min = sanitize_version_display(min_server_version);

        if server_protocol < client_protocol {
            return Self::ServerProtocolOutdated {
                server_version: clean_server,
                server_protocol,
                client_protocol,
            };
        }
        if server_protocol > client_protocol {
            return Self::ClientProtocolOutdated {
                server_version: clean_server,
                server_protocol,
                client_protocol,
            };
        }

        let server_sv = SemVer::parse(server_version);
        let min_sv = SemVer::parse(min_server_version);
        let client_sv = SemVer::parse(client_version);

        if let (Some(sv), Some(min)) = (&server_sv, &min_sv)
            && sv < min
        {
            return Self::ServerVersionUnsupported {
                server_version: clean_server,
                min_server_version: clean_min,
                server_protocol,
            };
        }

        if let (Some(sv), Some(cv)) = (&server_sv, &client_sv)
            && sv < cv
        {
            return Self::ServerUpdateRecommended {
                server_version: clean_server,
                client_version: clean_client,
                server_protocol,
            };
        }

        Self::Compatible {
            server_version: clean_server,
            server_protocol,
        }
    }

    /// Returns `true` when sync is permitted (including non-blocking warning states).
    #[must_use]
    pub fn is_compatible(&self) -> bool {
        !self.is_blocked()
    }

    /// Returns `true` when sync must be blocked due to version or protocol incompatibility.
    #[must_use]
    pub fn is_blocked(&self) -> bool {
        matches!(
            self,
            Self::ServerProtocolOutdated { .. }
                | Self::ClientProtocolOutdated { .. }
                | Self::ServerVersionUnsupported { .. }
        )
    }

    /// Returns `true` when sync works but a non-blocking server update recommendation applies.
    #[must_use]
    pub fn is_warning(&self) -> bool {
        matches!(self, Self::ServerUpdateRecommended { .. })
    }

    /// Returns `true` when the incompatibility requires updating `papercraft-server`.
    #[must_use]
    pub fn requires_server_update(&self) -> bool {
        matches!(
            self,
            Self::ServerProtocolOutdated { .. } | Self::ServerVersionUnsupported { .. }
        )
    }

    /// Returns `true` when the incompatibility requires updating the PaperCraft client app.
    #[must_use]
    pub fn requires_client_update(&self) -> bool {
        matches!(self, Self::ClientProtocolOutdated { .. })
    }

    /// Returns an actionable plain-English warning or blocking error message, or `None` when
    /// fully compatible.
    #[must_use]
    pub fn user_message(&self) -> Option<String> {
        match self {
            Self::Compatible { .. } => None,
            Self::ServerUpdateRecommended {
                server_version,
                client_version,
                ..
            } => Some(format!(
                "Connected papercraft-server (v{server_version}) is behind PaperCraft v{client_version}. Sync still works, but updating papercraft-server is recommended."
            )),
            Self::ServerProtocolOutdated {
                server_version,
                server_protocol,
                client_protocol,
            } => {
                let ver_note = format_version_prefix(server_version);
                Some(format!(
                    "Sync blocked: papercraft-server ({ver_note}protocol v{server_protocol}) is incompatible with this PaperCraft client app (protocol v{client_protocol}). Export a local backup (.pcraftpkg) before updating, then update papercraft-server."
                ))
            }
            Self::ClientProtocolOutdated {
                server_version,
                server_protocol,
                client_protocol,
            } => {
                let ver_note = format_version_prefix(server_version);
                Some(format!(
                    "Sync blocked: papercraft-server ({ver_note}protocol v{server_protocol}) requires a newer PaperCraft client app (this app supports protocol v{client_protocol}). Export a local backup (.pcraftpkg) before updating, then update the PaperCraft app."
                ))
            }
            Self::ServerVersionUnsupported {
                server_version,
                min_server_version,
                ..
            } => Some(format!(
                "Sync blocked: papercraft-server v{server_version} is below the minimum compatible version (v{min_server_version}). Export a local backup (.pcraftpkg) before updating, then update papercraft-server."
            )),
        }
    }
}

impl fmt::Display for ServerCompatibilityStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(msg) = self.user_message() {
            return f.write_str(&msg);
        }
        match self {
            Self::Compatible {
                server_version,
                server_protocol,
            } if !server_version.is_empty() => write!(
                f,
                "Server v{server_version} (protocol v{server_protocol}) is compatible."
            ),
            Self::Compatible {
                server_protocol, ..
            } => write!(f, "Server (protocol v{server_protocol}) is compatible."),
            _ => Ok(()),
        }
    }
}

fn format_version_prefix(server_version: &str) -> String {
    if server_version.is_empty() {
        String::new()
    } else {
        format!("v{server_version}, ")
    }
}

fn sanitize_version_display(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control() && !c.is_whitespace())
        .take(MAX_DISPLAY_VERSION_LEN)
        .collect();
    cleaned
        .strip_prefix(['v', 'V'])
        .unwrap_or(&cleaned)
        .to_string()
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SemVer {
    major: u64,
    minor: u64,
    patch: u64,
    prerelease: Option<String>,
}

impl SemVer {
    fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.len() > MAX_VERSION_LEN {
            return None;
        }
        let no_prefix = trimmed.strip_prefix(['v', 'V']).unwrap_or(trimmed);
        let core_and_pre = match no_prefix.split_once('+') {
            Some((before, build)) => {
                if !is_valid_dot_identifiers(build) {
                    return None;
                }
                before
            }
            None => no_prefix,
        };
        let (core, prerelease) = match core_and_pre.split_once('-') {
            Some((c, pre)) => {
                if !is_valid_dot_identifiers(pre) {
                    return None;
                }
                (c, Some(pre.to_string()))
            }
            None => (core_and_pre, None),
        };

        let mut parts = core.split('.');
        let major = parse_numeric_part(parts.next()?)?;
        let minor = parse_numeric_part(parts.next()?)?;
        let patch = parse_numeric_part(parts.next()?)?;
        if parts.next().is_some() {
            return None;
        }
        Some(Self {
            major,
            minor,
            patch,
            prerelease,
        })
    }
}

fn parse_numeric_part(part: &str) -> Option<u64> {
    if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if part.len() > 1 && part.starts_with('0') {
        return None;
    }
    part.parse::<u64>().ok()
}

fn is_valid_dot_identifiers(raw: &str) -> bool {
    !raw.is_empty()
        && raw.split('.').all(|seg| {
            !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

fn compare_prerelease_segment(a: &str, b: &str) -> Ordering {
    let a_num = a.bytes().all(|ch| ch.is_ascii_digit());
    let b_num = b.bytes().all(|ch| ch.is_ascii_digit());
    match (a_num, b_num) {
        (true, true) => {
            let a_trim = a.trim_start_matches('0');
            let b_trim = b.trim_start_matches('0');
            a_trim
                .len()
                .cmp(&b_trim.len())
                .then_with(|| a_trim.cmp(b_trim))
        }
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        (false, false) => a.cmp(b),
    }
}

fn compare_prereleases(a: &str, b: &str) -> Ordering {
    let mut a_segs = a.split('.');
    let mut b_segs = b.split('.');
    loop {
        match (a_segs.next(), b_segs.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(sa), Some(sb)) => {
                let ord = compare_prerelease_segment(sa, sb);
                if ord != Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        self.major
            .cmp(&other.major)
            .then_with(|| self.minor.cmp(&other.minor))
            .then_with(|| self.patch.cmp(&other.patch))
            .then_with(|| match (&self.prerelease, &other.prerelease) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => compare_prereleases(a, b),
            })
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::LocalDiscoverySummary;

    fn info_with(version: &str, protocol_version: u32) -> ServerInfoResponse {
        ServerInfoResponse {
            status: "ok".to_string(),
            service: "papercraft-server".to_string(),
            version: version.to_string(),
            protocol_version,
            registration_open: true,
            storage_engine: "redb".to_string(),
            max_notebook_bytes: 1024,
            local_discovery: LocalDiscoverySummary::default(),
            server_id: None,
        }
    }

    #[test]
    fn defaults_match_initial_protocol_and_min_server_version() {
        assert_eq!(PROTOCOL_VERSION, 21);
        assert_eq!(MIN_COMPATIBLE_SERVER_VERSION, "0.18.0");
    }

    #[test]
    fn v20_server_is_blocked_by_v21_client() {
        let info = info_with("0.18.2", 20);
        let status = ServerCompatibilityStatus::evaluate(&info, "0.18.2");
        assert!(status.is_blocked());
        assert_eq!(
            status,
            ServerCompatibilityStatus::ServerProtocolOutdated {
                server_version: "0.18.2".to_string(),
                server_protocol: 20,
                client_protocol: PROTOCOL_VERSION,
            }
        );
    }

    #[test]
    fn v17_server_is_blocked_by_v18_client() {
        let info = info_with("0.17.5", 17);
        let status = ServerCompatibilityStatus::evaluate(&info, "0.18.0");
        assert!(status.is_blocked());
        assert_eq!(
            status,
            ServerCompatibilityStatus::ServerProtocolOutdated {
                server_version: "0.17.5".to_string(),
                server_protocol: 17,
                client_protocol: PROTOCOL_VERSION,
            }
        );
    }

    #[test]
    fn v18_server_is_blocked_by_v19_client() {
        let info = info_with("0.18.0", 18);
        let status = ServerCompatibilityStatus::evaluate(&info, "0.18.1");
        assert!(status.is_blocked());
        assert_eq!(
            status,
            ServerCompatibilityStatus::ServerProtocolOutdated {
                server_version: "0.18.0".to_string(),
                server_protocol: 18,
                client_protocol: PROTOCOL_VERSION,
            }
        );
    }

    #[test]
    fn v19_server_is_blocked_by_v20_client() {
        let info = info_with("0.18.2", 19);
        let status = ServerCompatibilityStatus::evaluate(&info, "0.18.3");
        assert!(status.is_blocked());
        assert_eq!(
            status,
            ServerCompatibilityStatus::ServerProtocolOutdated {
                server_version: "0.18.2".to_string(),
                server_protocol: 19,
                client_protocol: PROTOCOL_VERSION,
            }
        );
    }

    #[test]
    fn v14_server_is_blocked_by_v15_client() {
        let info = info_with("0.15.0", 14);
        let status = ServerCompatibilityStatus::evaluate(&info, "0.15.0");
        assert!(status.is_blocked());
        assert_eq!(
            status,
            ServerCompatibilityStatus::ServerProtocolOutdated {
                server_version: "0.15.0".to_string(),
                server_protocol: 14,
                client_protocol: PROTOCOL_VERSION,
            }
        );
    }

    #[test]
    fn protocol_lower_blocks_and_instructs_server_update_with_backup() {
        let status = ServerCompatibilityStatus::evaluate_with_requirements(
            "0.11.0", 0, "0.11.1", 1, "0.11.0",
        );
        assert_eq!(
            status,
            ServerCompatibilityStatus::ServerProtocolOutdated {
                server_version: "0.11.0".to_string(),
                server_protocol: 0,
                client_protocol: 1,
            }
        );
        assert!(status.is_blocked());
        assert!(!status.is_compatible());
        assert!(!status.is_warning());
        assert!(status.requires_server_update());
        assert!(!status.requires_client_update());

        let msg = status.user_message().unwrap();
        assert!(msg.contains("papercraft-server"), "{msg}");
        assert!(msg.contains(".pcraftpkg"), "{msg}");
        assert!(msg.contains("protocol v0"), "{msg}");
        assert!(msg.contains("protocol v1"), "{msg}");

        // Higher client protocol vs PROTOCOL_VERSION also blocks even if server SemVer is newer.
        let status2 = ServerCompatibilityStatus::evaluate_with_requirements(
            "0.12.0", 1, "0.12.0", 2, "0.11.0",
        );
        assert!(matches!(
            status2,
            ServerCompatibilityStatus::ServerProtocolOutdated { .. }
        ));
        assert!(status2.is_blocked());
    }

    #[test]
    fn protocol_higher_blocks_and_instructs_client_update_with_backup() {
        let info = info_with("0.12.0", PROTOCOL_VERSION + 1);
        let status = ServerCompatibilityStatus::evaluate(&info, "0.11.1");
        assert_eq!(
            status,
            ServerCompatibilityStatus::ClientProtocolOutdated {
                server_version: "0.12.0".to_string(),
                server_protocol: PROTOCOL_VERSION + 1,
                client_protocol: PROTOCOL_VERSION,
            }
        );
        assert!(status.is_blocked());
        assert!(!status.is_compatible());
        assert!(!status.is_warning());
        assert!(!status.requires_server_update());
        assert!(status.requires_client_update());

        let msg = status.user_message().unwrap();
        assert!(msg.contains("PaperCraft"), "{msg}");
        assert!(msg.contains("update the PaperCraft app"), "{msg}");
        assert!(msg.contains(".pcraftpkg"), "{msg}");
    }

    #[test]
    fn server_semver_below_minimum_blocks_and_instructs_server_update_with_backup() {
        let min_tag = format!("v{MIN_COMPATIBLE_SERVER_VERSION}");
        for old_ver in [
            "0.1.0",
            "0.17.5",
            "0.17.6",
            "0.18.0-rc.1",
            "v0.10.0+build.3",
        ] {
            let info = info_with(old_ver, PROTOCOL_VERSION);
            let status = ServerCompatibilityStatus::evaluate(&info, "0.18.1");
            assert!(
                matches!(
                    status,
                    ServerCompatibilityStatus::ServerVersionUnsupported { .. }
                ),
                "expected ServerVersionUnsupported for {old_ver}, got {status:?}"
            );
            assert!(status.is_blocked(), "expected block for {old_ver}");
            assert!(!status.is_compatible());
            assert!(status.requires_server_update());
            assert!(!status.requires_client_update());

            let msg = status.user_message().unwrap();
            assert!(msg.contains("papercraft-server"), "{msg}");
            assert!(msg.contains(&min_tag), "{msg}");
            assert!(msg.contains(".pcraftpkg"), "{msg}");
        }
    }

    #[test]
    fn server_semver_between_minimum_and_client_warns_without_blocking() {
        let cases = [
            ("0.18.0", "0.18.1-rc.1"),
            ("0.18.0", "0.18.1"),
            ("0.18.1-rc.1", "0.18.1"),
            ("0.18.1-rc.2", "0.18.1-rc.10"),
            ("v0.18.0+git1", "0.19.0"),
        ];
        for (srv, cli) in cases {
            let info = info_with(srv, PROTOCOL_VERSION);
            let status = ServerCompatibilityStatus::evaluate(&info, cli);
            assert!(
                matches!(
                    status,
                    ServerCompatibilityStatus::ServerUpdateRecommended { .. }
                ),
                "expected warning for server={srv} client={cli}, got {status:?}"
            );
            assert!(!status.is_blocked());
            assert!(status.is_compatible());
            assert!(status.is_warning());
            assert!(!status.requires_server_update());
            assert!(!status.requires_client_update());

            let msg = status.user_message().unwrap();
            assert!(msg.contains("papercraft-server"), "{msg}");
            assert!(msg.contains("recommended"), "{msg}");
            assert!(!msg.contains("Sync blocked"), "{msg}");
        }
    }

    #[test]
    fn server_semver_equal_or_above_client_is_fully_compatible() {
        let cases = [
            ("0.18.0", "0.18.0"),
            ("0.18.1-rc.1", "0.18.1-rc.1"),
            ("0.18.1", "0.18.1-rc.1"),
            ("0.18.2", "0.18.1"),
            ("0.19.0", "0.18.1"),
            ("1.0.0", "0.18.1"),
            ("v0.18.1+meta", "0.18.1"),
        ];
        for (srv, cli) in cases {
            let info = info_with(srv, PROTOCOL_VERSION);
            let status = ServerCompatibilityStatus::evaluate(&info, cli);
            assert!(
                matches!(status, ServerCompatibilityStatus::Compatible { .. }),
                "expected Compatible for server={srv} client={cli}, got {status:?}"
            );
            assert!(!status.is_blocked());
            assert!(status.is_compatible());
            assert!(!status.is_warning());
            assert_eq!(status.user_message(), None);
        }
    }

    #[test]
    fn hostile_and_malformed_version_inputs_are_sanitized_without_panicking() {
        // Matching protocol with malformed/empty server version avoids false-blocking,
        // while sanitizing control chars in Display output.
        let malformed = info_with("  \n\tnot-semver\x07  ", PROTOCOL_VERSION);
        let status = ServerCompatibilityStatus::evaluate(&malformed, "0.11.1");
        assert!(status.is_compatible());
        assert!(!status.to_string().contains('\n'));
        assert!(!status.to_string().contains('\x07'));

        // Protocol mismatch still blocks even if version string is malformed or empty.
        let bad_proto = info_with("bad\r\nver", PROTOCOL_VERSION + 3);
        let blocked = ServerCompatibilityStatus::evaluate(&bad_proto, "0.11.1");
        assert!(blocked.is_blocked());
        let msg = blocked.user_message().unwrap();
        assert!(!msg.contains('\r') && !msg.contains('\n'), "{msg}");
        assert!(msg.contains("badver"), "{msg}");

        // Empty server version on protocol mismatch omits empty `v,` prefix.
        let empty_ver = info_with("", 0);
        let msg_empty = ServerCompatibilityStatus::evaluate(&empty_ver, "0.11.1")
            .user_message()
            .unwrap();
        assert!(!msg_empty.contains("(v,"), "{msg_empty}");
        assert!(msg_empty.contains("(protocol v0)"), "{msg_empty}");
    }
}
