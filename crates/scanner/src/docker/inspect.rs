//! Turns the JSON of `docker inspect` into the facts that matter here. The
//! environment and the command of a container may hold secrets, so they are
//! never picked up.

use std::{collections::HashMap, path::PathBuf};

use serde::Deserialize;
use serde_json::Value;

use super::time;

/// What Docker says about one container.
#[derive(Debug, Clone, Default)]
pub struct RawContainer {
    pub id: String,
    pub name: String,
    pub image: String,
    pub state: State,
    pub created_at: Option<i64>,
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
    /// Started with `--rm`.
    pub removes_itself: bool,
    /// The folder its labels name, as this system spells it.
    pub folder: Option<PathBuf>,
    /// Folders and files of this machine that it can see.
    pub binds: Vec<PathBuf>,
    /// Names of the volumes it mounts.
    pub volumes: Vec<String>,
    pub ports: Vec<u16>,
    pub compose_project: Option<String>,
    /// Compose files it was made from, for a service that Compose would make
    /// again. `None` for everything else.
    pub recipe: Option<Vec<PathBuf>>,
    /// The tool that looks after it, if that is not the person.
    pub manager: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum State {
    Created,
    Running,
    Paused,
    Restarting,
    Removing,
    Exited,
    Dead,
    #[default]
    Unclear,
}

impl State {
    /// Its processes exist.
    pub fn is_alive(self) -> bool {
        matches!(self, Self::Running | Self::Paused | Self::Restarting)
    }
}

#[derive(Debug, Clone, Default)]
pub struct RawVolume {
    pub name: String,
    pub created_at: Option<i64>,
    pub anonymous: bool,
    pub compose_project: Option<String>,
}

/// Go writes an empty list or map as `null`, and engines differ in what they
/// leave out.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ContainerJson {
    id: String,
    name: Option<String>,
    created: Option<String>,
    state: Option<StateJson>,
    config: Option<ConfigJson>,
    host_config: Option<HostJson>,
    /// Podman only.
    image_name: Option<String>,
    /// Podman only: keeps the network of a pod open.
    is_infra: Option<bool>,
    /// Without this, nobody can say which volumes are in use.
    mounts: Vec<MountJson>,
    network_settings: Option<NetworkJson>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct StateJson {
    status: Option<String>,
    started_at: Option<String>,
    finished_at: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ConfigJson {
    image: Option<String>,
    labels: Option<Labels>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct HostJson {
    auto_remove: Option<bool>,
}

type Labels = HashMap<String, Option<String>>;

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct MountJson {
    r#type: Option<String>,
    name: Option<String>,
    source: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct NetworkJson {
    ports: Option<HashMap<String, Option<Vec<BindingJson>>>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct BindingJson {
    host_port: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct VolumeJson {
    name: String,
    created_at: Option<String>,
    labels: Option<Labels>,
    /// Podman only.
    anonymous: Option<bool>,
}

/// `None` when it does not look like a container. Why is not said: the error
/// could quote a secret.
pub fn container(json: Value) -> Option<RawContainer> {
    let json: ContainerJson = serde_json::from_value(json).ok()?;
    if json.id.is_empty() {
        return None;
    }
    let config = json.config.unwrap_or(ConfigJson { image: None, labels: None });
    let labels = config.labels.unwrap_or_default();
    let label = |key: &str| labels.get(key)?.as_deref().filter(|value| !value.is_empty());
    let name = json.name.unwrap_or_default();
    let name = name.trim_start_matches('/').to_owned();

    let compose_folder = label("com.docker.compose.project.working_dir");
    let dev_folder = label("devcontainer.local_folder");
    let folder = [compose_folder, dev_folder]
        .into_iter()
        .flatten()
        .find_map(|folder| host_path(folder, false, cfg!(windows)));

    let compose_project = label("com.docker.compose.project").map(str::to_owned);
    let one_off =
        label("com.docker.compose.oneoff").is_some_and(|v| v.eq_ignore_ascii_case("true"));
    // People work inside a dev container, so it holds more than its recipe.
    let recipe = (compose_project.is_some() && !one_off && dev_folder.is_none()).then(|| {
        let files = label("com.docker.compose.project.config_files").unwrap_or_default();
        files
            .split(',')
            .filter(|file| !file.is_empty())
            .filter_map(|file| match host_path(file, false, cfg!(windows)) {
                Some(file) => Some(file),
                // Old versions of Compose wrote them relative to the folder.
                None if file.contains([':', '\\']) => None,
                None => folder.as_ref().map(|folder| folder.join(file)),
            })
            .collect()
    });

    let (mut binds, mut volumes) = (Vec::new(), Vec::new());
    for mount in json.mounts {
        match mount.r#type.as_deref() {
            Some("bind") => binds
                .extend(mount.source.and_then(|source| host_path(&source, true, cfg!(windows)))),
            _ => volumes.extend(mount.name.filter(|name| !name.is_empty())),
        }
    }
    volumes.sort();
    volumes.dedup();

    let ports = json.network_settings.and_then(|network| network.ports).unwrap_or_default();
    let mut ports: Vec<u16> = ports
        .into_values()
        .flatten()
        .flatten()
        .filter_map(|binding| binding.host_port?.parse().ok())
        .filter(|&port| port != 0)
        .collect();
    ports.sort_unstable();
    ports.dedup();

    let state =
        json.state.unwrap_or(StateJson { status: None, started_at: None, finished_at: None });
    let when = |text: Option<String>| time::parse(&text?);
    Some(RawContainer {
        manager: manager(&name, &labels)
            .or(json.is_infra.is_some_and(|infra| infra).then_some("a Podman pod")),
        id: json.id,
        name,
        image: config.image.or(json.image_name).unwrap_or_default(),
        state: match state.status.as_deref() {
            Some("created" | "configured" | "initialized") => State::Created,
            Some("running" | "stopping") => State::Running,
            Some("paused") => State::Paused,
            Some("restarting") => State::Restarting,
            Some("removing") => State::Removing,
            Some("exited" | "stopped") => State::Exited,
            Some("dead") => State::Dead,
            _ => State::Unclear,
        },
        created_at: when(json.created),
        started_at: when(state.started_at),
        finished_at: when(state.finished_at),
        removes_itself: json.host_config.is_some_and(|host| host.auto_remove == Some(true)),
        folder,
        binds,
        volumes,
        ports,
        compose_project,
        recipe,
    })
}

pub fn volume(json: Value) -> Option<RawVolume> {
    let json: VolumeJson = serde_json::from_value(json).ok()?;
    let labels = json.labels.unwrap_or_default();
    // Docker names a volume itself with 32 random bytes. The label is newer.
    let random = json.name.len() == 64 && json.name.bytes().all(|c| c.is_ascii_hexdigit());
    Some(RawVolume {
        anonymous: json.anonymous == Some(true)
            || labels.contains_key("com.docker.volume.anonymous")
            || random,
        created_at: json.created_at.and_then(|text| time::parse(&text)),
        compose_project: labels.get("com.docker.compose.project").cloned().flatten(),
        name: json.name,
    })
}

/// Tools that make containers for themselves and expect to find them again.
fn manager(name: &str, labels: &Labels) -> Option<&'static str> {
    let has = |start: &str| labels.keys().any(|key| key.starts_with(start));
    let by_label = [
        ("io.kubernetes.", "Kubernetes"),
        ("io.x-k8s.", "Kubernetes"),
        ("name.minikube.sigs.k8s.io", "Kubernetes"),
        ("k3d.", "Kubernetes"),
        ("com.docker.desktop.extension", "a Docker Desktop extension"),
        ("com.docker.swarm.", "Docker Swarm"),
        ("org.testcontainers", "Testcontainers"),
        ("com.microsoft.developer.usvc-dev.", "Aspire"),
    ];
    let by_name = [("k8s_", "Kubernetes"), ("buildx_buildkit_", "Docker's image builder")];
    let extension = labels
        .get("com.docker.compose.project")
        .and_then(|project| project.as_deref())
        .is_some_and(|project| project.ends_with("-desktop-extension"));
    by_label
        .into_iter()
        .find(|(start, _)| has(start))
        .or_else(|| by_name.into_iter().find(|(start, _)| name.starts_with(start)))
        .map(|(_, tool)| tool)
        .or(extension.then_some("a Docker Desktop extension"))
}

/// A path that Docker reports, as this machine spells it. `None` when it is
/// not a path on this machine, such as a folder inside WSL seen from Windows:
/// only looking at one could start WSL.
fn host_path(text: &str, bind: bool, windows: bool) -> Option<PathBuf> {
    if !windows {
        // Docker Desktop shows the engine the Mac's own folders below here.
        let path = text.strip_prefix("/host_mnt").filter(|path| bind && path.starts_with('/'));
        return Some(path.unwrap_or(text)).filter(|path| path.starts_with('/')).map(PathBuf::from);
    }
    let text = text.replace('\\', "/");
    // How WSL and the engine inside it see the drives of Windows.
    let below = ["/run/desktop/mnt/host/", "/host_mnt/", "/mnt/"]
        .into_iter()
        .find_map(|start| text.strip_prefix(start));
    let (drive, rest) = match below {
        Some(below) => below.split_once('/').unwrap_or((below, "")),
        None => text.split_once(":/")?,
    };
    let [letter] = drive.as_bytes() else { return None };
    letter
        .is_ascii_alphabetic()
        .then(|| format!(r"{}:\{}", letter.to_ascii_uppercase() as char, rest.replace('/', r"\")))
        .map(PathBuf::from)
}

/// Reads what `docker system df --verbose` says about volumes.
pub fn volume_sizes(json: &[u8]) -> HashMap<String, u64> {
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Used {
        name: String,
        size: String,
    }
    let volumes: Vec<Used> = serde_json::from_slice(json).unwrap_or_default();
    volumes.into_iter().filter_map(|used| Some((used.name, bytes(&used.size)?))).collect()
}

/// "1.234GB", as Docker writes it: in thousands, not in 1024s.
fn bytes(text: &str) -> Option<u64> {
    let unit = text.find(|c: char| c.is_ascii_alphabetic())?;
    let number: f64 = text[..unit].trim().parse().ok()?;
    let power = ["b", "kb", "mb", "gb", "tb", "pb"]
        .iter()
        .position(|name| text[unit..].trim().eq_ignore_ascii_case(name))?;
    Some((number * 1000f64.powi(power as i32)) as u64)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use serde_json::json;

    use super::*;

    #[test]
    fn reads_a_compose_container() {
        // Shortened output of `docker inspect`, with its nulls.
        let found = container(json!({
            "Id": "ab".repeat(32),
            "Created": "2025-02-17T17:43:39.64001363Z",
            "Path": "docker-entrypoint.sh",
            "Args": ["postgres", "--password=hunter2"],
            "State": {
                "Status": "exited", "Running": false, "Paused": false, "Restarting": false,
                "OOMKilled": false, "Dead": false, "Pid": 0, "ExitCode": 0, "Error": "",
                "StartedAt": "2025-02-17T17:43:40.1Z",
                "FinishedAt": "2025-02-18T17:43:40.123456789Z"
            },
            "Image": "sha256:72297848456d5d37d1262630108ab308d3e9ec7ed1c3286a32fe09856619a782",
            "Name": "/app-db-1",
            "HostConfig": { "Binds": null, "PortBindings": {}, "AutoRemove": false },
            "Mounts": [
                { "Type": "volume", "Name": "app_data", "Source": "/var/lib/docker/volumes/app_data/_data",
                  "Destination": "/var/lib/postgresql/data", "Driver": "local", "Mode": "z",
                  "RW": true, "Propagation": "" },
                { "Type": "tmpfs", "Source": "", "Destination": "/tmp" }
            ],
            "Config": {
                "Env": ["POSTGRES_PASSWORD=hunter2"],
                "Cmd": ["postgres"],
                "Image": "postgres:16",
                "Volumes": null,
                "Labels": {
                    "com.docker.compose.oneoff": "False",
                    "com.docker.compose.project": "app",
                    "com.docker.compose.project.config_files": "/code/app/compose.yml,/code/app/more.yml",
                    "com.docker.compose.project.working_dir": "/code/app",
                    "com.docker.compose.service": "db"
                }
            },
            "NetworkSettings": { "Ports": {
                "5432/tcp": [
                    { "HostIp": "0.0.0.0", "HostPort": "5433" },
                    { "HostIp": "::", "HostPort": "5433" }
                ],
                "80/tcp": null
            } }
        }))
        .unwrap();
        assert_eq!((found.name.as_str(), found.image.as_str()), ("app-db-1", "postgres:16"));
        assert_eq!(found.state, State::Exited);
        assert_eq!(found.finished_at, Some(1_739_900_620_123));
        assert_eq!(found.ports, [5433]);
        assert_eq!(found.volumes, ["app_data"]);
        assert_eq!(found.compose_project.as_deref(), Some("app"));
        assert_eq!(found.manager, None);
        if cfg!(unix) {
            assert_eq!(found.folder.as_deref(), Some(Path::new("/code/app")));
            let files = ["/code/app/compose.yml", "/code/app/more.yml"].map(PathBuf::from);
            assert_eq!(found.recipe.as_deref(), Some(&files[..]));
        }
        assert!(!format!("{found:?}").contains("hunter2"));
    }

    #[test]
    fn knows_a_container_that_removes_itself() {
        let removes_itself = |host: Value| {
            let json = json!({ "Id": "a", "Mounts": [], "HostConfig": host });
            container(json).unwrap().removes_itself
        };
        assert!(removes_itself(json!({ "AutoRemove": true })));
        assert!(!removes_itself(json!({ "AutoRemove": false })));
        assert!(!removes_itself(json!({})) && !removes_itself(json!(null)));
    }

    #[test]
    fn missing_and_null_fields_are_fine() {
        let bare = container(json!({ "Id": "a", "Mounts": [] })).unwrap();
        assert_eq!((bare.state, bare.created_at, bare.recipe), (State::Unclear, None, None));
        let nulls = container(json!({
            "Id": "a", "Name": null, "Created": null, "Mounts": [{ "Type": null }],
            "State": { "Status": null, "StartedAt": "0001-01-01T00:00:00Z" },
            "Config": { "Labels": null }, "NetworkSettings": { "Ports": null }
        }))
        .unwrap();
        assert_eq!((nulls.name.as_str(), nulls.started_at), ("", None));

        // Unknown mounts would make a volume look unused.
        assert!(container(json!({ "Id": "a" })).is_none());
        assert!(container(json!({ "Id": "a", "Mounts": null })).is_none());
        assert!(container(json!({ "Mounts": [] })).is_none());
        assert!(container(json!({ "Id": "", "Mounts": [] })).is_none());
        assert!(container(json!("text")).is_none());
    }

    #[test]
    fn knows_every_state() {
        for (state, texts) in [
            (State::Created, &["created", "configured", "initialized"][..]),
            (State::Running, &["running", "stopping"]),
            (State::Paused, &["paused"]),
            (State::Restarting, &["restarting"]),
            (State::Removing, &["removing"]),
            (State::Exited, &["exited", "stopped"]),
            (State::Dead, &["dead"]),
            (State::Unclear, &["something new"]),
        ] {
            for text in texts {
                let json = json!({ "Id": "a", "Mounts": [], "State": { "Status": text } });
                assert_eq!(container(json).unwrap().state, state, "{text}");
            }
        }
    }

    #[test]
    fn old_compose_files_are_relative_to_the_folder() {
        let folder = if cfg!(windows) { r"C:\code\app" } else { "/code/app" };
        let found = container(json!({
            "Id": "a",
            "Mounts": [{ "Type": "bind", "Source": folder }, { "Type": "bind" }],
            "Config": { "Labels": {
                "com.docker.compose.project": "app",
                "com.docker.compose.service": "db",
                "com.docker.compose.project.working_dir": folder,
                "com.docker.compose.project.config_files": "compose.yml,odd:name.yml"
            } }
        }))
        .unwrap();
        assert_eq!(found.binds, [Path::new(folder)]);
        assert_eq!(found.recipe, Some(vec![Path::new(folder).join("compose.yml")]));
    }

    #[test]
    fn only_a_compose_service_has_a_recipe() {
        let recipe = |labels: Value| {
            let json = json!({ "Id": "a", "Mounts": [], "Config": { "Labels": labels } });
            container(json).unwrap().recipe.is_some()
        };
        assert!(recipe(json!({ "com.docker.compose.project": "app" })));
        assert!(!recipe(json!({})));
        assert!(!recipe(json!({
            "com.docker.compose.project": "app", "com.docker.compose.oneoff": "True"
        })));
        assert!(!recipe(json!({
            "com.docker.compose.project": "app", "devcontainer.local_folder": "/code/app"
        })));
    }

    #[test]
    fn knows_containers_that_tools_look_after() {
        let manager = |name: &str, label: &str| {
            let labels = json!({ label: "x" });
            let json =
                json!({ "Id": "a", "Name": name, "Mounts": [], "Config": { "Labels": labels } });
            container(json).unwrap().manager
        };
        assert_eq!(manager("/k8s_POD_etcd", "a"), Some("Kubernetes"));
        assert_eq!(manager("/kind", "io.x-k8s.kind.cluster"), Some("Kubernetes"));
        assert_eq!(manager("/x", "org.testcontainers.ryuk"), Some("Testcontainers"));
        assert_eq!(manager("/x", "com.microsoft.developer.usvc-dev.name"), Some("Aspire"));
        assert_eq!(manager("/buildx_buildkit_a0", "a"), Some("Docker's image builder"));
        assert_eq!(manager("/app", "com.docker.compose.project"), None);
        let infra = json!({ "Id": "a", "Mounts": [], "IsInfra": true });
        assert_eq!(container(infra).unwrap().manager, Some("a Podman pod"));
    }

    #[test]
    fn knows_volumes_without_a_name() {
        let anonymous = |json: Value| volume(json).unwrap().anonymous;
        let random = "0f".repeat(32);
        assert!(anonymous(json!({ "Name": random, "Labels": null })));
        assert!(anonymous(json!({
            "Name": random, "CreatedAt": "2025-02-17T17:43:39Z", "Driver": "local",
            "Labels": { "com.docker.volume.anonymous": "" }, "Mountpoint": "/x", "Options": null,
            "Scope": "local"
        })));
        assert!(anonymous(json!({ "Name": "x", "Anonymous": true })));
        assert!(!anonymous(json!({ "Name": "app_data", "Labels": {} })));
        assert!(!anonymous(json!({ "Name": "0f".repeat(31) })));
        let compose = json!({ "Name": "a", "Labels": { "com.docker.compose.project": "app" } });
        assert_eq!(volume(compose).unwrap().compose_project.as_deref(), Some("app"));
        assert!(volume(json!({})).is_none());
    }

    #[test]
    fn spells_paths_as_this_system_does() {
        let mac = |text| host_path(text, true, false);
        assert_eq!(mac("/host_mnt/Users/me/app"), Some("/Users/me/app".into()));
        assert_eq!(mac("/Users/me/app"), Some("/Users/me/app".into()));
        assert_eq!(mac("/host_mnt"), Some("/host_mnt".into()));
        assert_eq!(mac(r"C:\code\app"), None);
        assert_eq!(host_path("/host_mnt/x", false, false), Some("/host_mnt/x".into()));

        let windows = |text| host_path(text, true, true).map(|path| path.display().to_string());
        let app = Some(r"C:\code\app".to_owned());
        for text in [
            r"C:\code\app",
            "c:/code/app",
            "/run/desktop/mnt/host/c/code/app",
            "/host_mnt/c/code/app",
            "/mnt/c/code/app",
        ] {
            assert_eq!(windows(text), app, "{text}");
        }
        assert_eq!(windows("/mnt/d"), Some(r"D:\".into()));
        for text in [
            "/home/me/app",
            "/mnt/wsl/app",
            "/run/desktop/mnt/host/wsl/docker-desktop-bind-mounts/Ubuntu/1a",
            r"\\wsl.localhost\Ubuntu\home\me\app",
            r"\\wsl$\Ubuntu\home\me",
            "app",
            "",
        ] {
            assert_eq!(windows(text), None, "{text}");
        }
    }

    #[test]
    fn reads_the_sizes_of_volumes() {
        let json = br#"[{"Availability":"N/A","Links":"0","Name":"a","Size":"1.234GB"},
            {"Name":"b","Size":"0B"},{"Name":"c","Size":"N/A"},{"Name":"d","Size":"12kB"}]"#;
        let sizes = volume_sizes(json);
        let expected = [("a", 1_234_000_000), ("b", 0), ("d", 12_000)];
        assert_eq!(sizes, expected.map(|(name, size)| (name.to_owned(), size)).into());
        assert!(volume_sizes(b"<no value>").is_empty());
    }
}
