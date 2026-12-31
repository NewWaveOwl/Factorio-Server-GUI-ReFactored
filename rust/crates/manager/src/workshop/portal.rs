//! Only the official service receives credentials. Errors, URLs and response
//! bodies from the upstream service must never reach logs or progress events.
use super::*;
use reqwest::{Client, RequestBuilder};
use sha1::Sha1;
use std::{io::Write, time::Duration};
const ERROR: &str = "Factorio service unavailable or request rejected";
const LOGIN: &str = "portal login required";

#[derive(Deserialize, Clone)]
pub(super) struct Credentials {
    username: String,
    token: String,
}

fn client() -> Check<Client> {
    Client::builder()
        .https_only(true)
        .referer(false)
        .timeout(Duration::from_secs(600))
        .connect_timeout(Duration::from_secs(12))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            let host = attempt.url().host_str().unwrap_or("");
            if attempt.previous().len() < 4
                && attempt.url().scheme() == "https"
                && host.ends_with(".factorio.com")
            {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .build()
        .map_err(|_| ERROR)
}
async fn metadata(request: RequestBuilder) -> Check<Value> {
    let mut response = request
        .timeout(Duration::from_secs(45))
        .send()
        .await
        .map_err(|_| ERROR)?;
    if !response.status().is_success() {
        return Err(ERROR);
    }
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| ERROR)? {
        if data.len() + chunk.len() > 8 << 20 {
            return Err(ERROR);
        }
        data.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&data).map_err(|_| ERROR)
}
fn credentials(user: &Credentials) -> [(&str, &str); 2] {
    [("username", &user.username), ("token", &user.token)]
}
pub(super) async fn login(user: &str, secret: &str, password: bool) -> Check<Credentials> {
    if user.is_empty() || secret.is_empty() {
        return Err(LOGIN);
    }
    let auth = if password {
        let data = metadata(
            client()?
                .post("https://auth.factorio.com/api-login")
                .form(&[
                    ("username", user),
                    ("password", secret),
                    ("api_version", "6"),
                    ("require_game_ownership", "true"),
                ]),
        )
        .await?;
        serde_json::from_value(data).map_err(|_| LOGIN)?
    } else {
        Credentials {
            username: user.into(),
            token: secret.into(),
        }
    };
    metadata(
        client()?
            .get("https://mods.factorio.com/api/bookmarks")
            .query(&credentials(&auth)),
    )
    .await?;
    Ok(auth)
}
pub(super) async fn channels() -> Check<Value> {
    metadata(client()?.get("https://factorio.com/api/latest-releases")).await
}
pub(super) async fn search(name: &str, page: u32) -> Check<Value> {
    let client = client()?;
    if name.is_empty() {
        return metadata(
            client
                .get("https://mods.factorio.com/api/mods")
                .query(&[("page", page.max(1)), ("page_size", 25)]),
        )
        .await;
    }
    component(name)?;
    let mut url = reqwest::Url::parse("https://mods.factorio.com/api/mods").map_err(|_| ERROR)?;
    url.path_segments_mut().map_err(|_| ERROR)?.push(name);
    metadata(client.get(url)).await
}
fn release(data: &Value, v: &str) -> Check<(String, String)> {
    let row = data["releases"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["version"] == v))
        .ok_or("requested portal release missing")?;
    let url = row["download_url"].as_str().ok_or(ERROR)?;
    let checksum = row["sha1"].as_str().ok_or(ERROR)?;
    if !url.starts_with("/download/")
        || url.contains(['?', '#', '\\'])
        || url.contains("..")
        || checksum.len() != 40
    {
        return Err(ERROR);
    }
    Ok((format!("https://mods.factorio.com{url}"), checksum.into()))
}

async fn download_file(
    root: &Path,
    req: RequestBuilder,
    checksum: Option<String>,
    cancel: &mut watch::Receiver<bool>,
    progress: impl Fn(u64) -> Check<()>,
) -> Check<tempfile::NamedTempFile> {
    let mut response = tokio::select! {
        response=req.send()=>response.map_err(|_|ERROR)?,
        _=cancel.wait_for(|c|*c)=>return Err(CANCEL)
    };
    if !response.status().is_success() {
        return Err(ERROR);
    }
    let mut file = tempfile::NamedTempFile::new_in(root).map_err(|_| IO)?;
    let mut hash = Sha1::new();
    let mut bytes = 0;
    while let Some(chunk) = tokio::select! {
        chunk=response.chunk()=>chunk.map_err(|_|ERROR)?,
        _=cancel.wait_for(|c|*c)=>return Err(CANCEL)
    } {
        bytes += chunk.len() as u64;
        if bytes > 4 << 30 {
            return Err("download exceeds size limit");
        }
        hash.update(&chunk);
        file.write_all(&chunk).map_err(|_| IO)?;
        progress(bytes)?;
    }
    if bytes == 0 || checksum.is_some_and(|expected| format!("{:x}", hash.finalize()) != expected) {
        return Err("download integrity check failed");
    }
    Ok(file)
}

#[cfg(feature = "dashboard")]
fn compatible(row: &Value, series: &str) -> bool {
    row["info_json"]["factorio_version"] == series
        && row["version"].as_str().is_some_and(|v| version(v).is_ok())
}

#[cfg(feature = "dashboard")]
pub(crate) async fn catalog(
    name: &str,
    series: &str,
    installed: &Map<String>,
    updates: bool,
) -> Check<Value> {
    let mut results = Vec::new();
    if updates {
        let names: Vec<_> = installed.keys().map(String::as_str).collect();
        for chunk in names.chunks(25) {
            let data = metadata(client()?.get("https://mods.factorio.com/api/mods").query(&[
                ("namelist", chunk.join(",")),
                ("page_size", "25".to_owned()),
            ]))
            .await?;
            results.extend(data["results"].as_array().ok_or(ERROR)?.iter().cloned());
        }
    } else {
        let data = search(name, 1).await?;
        if name.is_empty() {
            results.extend(data["results"].as_array().ok_or(ERROR)?.iter().cloned())
        } else {
            results.push(data)
        }
    }
    let mut rows = Vec::new();
    for item in results {
        let id = item["name"].as_str().ok_or(ERROR)?;
        let releases = item["releases"]
            .as_array()
            .into_iter()
            .flatten()
            .chain(std::iter::once(&item["latest_release"]));
        let Some(latest) = releases
            .filter(|r| compatible(r, series))
            .max_by_key(|r| mods::version(r["version"].as_str().unwrap()).ok())
        else {
            continue;
        };
        let v = latest["version"].as_str().ok_or(ERROR)?;
        let current = installed.get(id);
        if updates && current.is_none_or(|old| mods::version(old).ok() >= mods::version(v).ok()) {
            continue;
        }
        rows.push(json!({"name":id,"title":item["title"],"summary":item["summary"],"version":v,"current":current}));
    }
    Ok(json!({"results":rows}))
}

#[cfg(feature = "dashboard")]
pub(crate) async fn stage(
    dir: &Path,
    name: &str,
    v: &str,
    series: &str,
    data: &Value,
) -> Check<()> {
    component(name)?;
    version(v)?;
    let filename = format!("{name}_{v}.zip");
    component(&filename)?;
    let user = Credentials {
        username: data["username"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or(LOGIN)?
            .into(),
        token: data["token"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or(LOGIN)?
            .into(),
    };
    let metadata = search(name, 1).await?;
    if !metadata["releases"]
        .as_array()
        .ok_or(ERROR)?
        .iter()
        .any(|row| row["version"] == v && compatible(row, series))
    {
        return Err(ERROR);
    }
    let (url, checksum) = release(&metadata, v)?;
    let (_tx, mut cancel) = watch::channel(false);
    let file = download_file(
        dir,
        client()?.get(url).query(&credentials(&user)),
        Some(checksum),
        &mut cancel,
        |_| Ok(()),
    )
    .await?;
    let target = dir.join(filename);
    let wanted = (name.to_owned(), v.to_owned());
    tokio::task::spawn_blocking(move || {
        archive::inspect_zip(file.path(), None)?;
        let info = mods::info_zip(file.path())?;
        if info.name == "core" || info.name == "base" || (info.name, info.version) != wanted {
            return Err(ERROR);
        }
        file.persist_noclobber(target).map_err(|_| IO)?;
        Ok(())
    })
    .await
    .map_err(|_| IO)?
}

impl Workshop {
    async fn download(
        &self,
        id: &str,
        req: RequestBuilder,
        checksum: Option<String>,
    ) -> Check<tempfile::NamedTempFile> {
        self.event(id, "downloading", 0)?;
        let mut cancel = self.cancel.subscribe();
        download_file(&self.root, req, checksum, &mut cancel, |bytes| {
            self.event(id, "downloading", bytes)
        })
        .await
    }
    pub(super) async fn fetch_game(&self, state: &mut State, v: &str) -> Check<()> {
        version(v)?;
        let req = client()?.get(format!(
            "https://www.factorio.com/get-download/{v}/headless/linux64"
        ));
        let file = self.download("", req, None).await?;
        self.event("", "caching", 0)?;
        state.downloads.insert(v.into(), self.store(file.path())?);
        Ok(())
    }
    pub(super) async fn fetch_mod(
        &self,
        state: &mut State,
        id: &str,
        name: &str,
        v: &str,
    ) -> Check<()> {
        component(name)?;
        version(v)?;
        if state.library.contains_key(&format!("{name}@{v}")) {
            return Ok(());
        }
        let user = self
            .credentials
            .lock()
            .map_err(|_| LOGIN)?
            .clone()
            .ok_or(LOGIN)?;
        let (url, checksum) = release(&search(name, 1).await?, v)?;
        let file = self
            .download(
                id,
                client()?.get(url).query(&credentials(&user)),
                Some(checksum),
            )
            .await?;
        archive::inspect_zip(file.path(), None)?;
        let (actual, version) = self.add(state, file.path())?;
        if actual != name || version != v {
            return Err("portal release identity mismatch");
        }
        Ok(())
    }
    pub(super) async fn fetch_missing(
        &self,
        state: &mut State,
        id: &str,
        m: &mut Manifest,
    ) -> Check<()> {
        let game = state
            .versions
            .get(&m.version)
            .ok_or("install the pinned game first")?
            .clone();
        for (name, pin) in &m.mods {
            if pin.enabled && !game.bundled.contains_key(name) {
                self.fetch_mod(state, id, name, &pin.version).await?;
            }
        }
        for _ in 0..128 {
            if state.resolve(m, &mut 2048, 0) {
                return Ok(());
            }
            let name = state.missing(m).ok_or("dependency conflict")?;
            let v = if let Some(bundled) = game.bundled.get(&name) {
                bundled.version.clone()
            } else {
                let data = search(&name, 1).await?;
                let series = m.version.rsplit_once('.').ok_or(BAD)?.0;
                let rules: Vec<_> = m
                    .mods
                    .iter()
                    .filter(|(_, p)| p.enabled)
                    .filter_map(|(k, _)| state.info(m, k))
                    .flat_map(|i| &i.dependencies)
                    .filter(|r| plan::target(r).0 == name)
                    .collect();
                let v = data["releases"]
                    .as_array()
                    .ok_or(ERROR)?
                    .iter()
                    .filter(|r| r["info_json"]["factorio_version"] == series)
                    .filter_map(|r| r["version"].as_str())
                    .filter(|v| {
                        rules.iter().all(|rule| {
                            mods::dependency(rule, &Map::from([(name.clone(), v.to_string())]))
                                .is_ok()
                        })
                    })
                    .max_by_key(|v| mods::version(v).ok())
                    .ok_or("no compatible dependency on portal")?;
                self.fetch_mod(state, id, &name, v).await?;
                v.to_owned()
            };
            m.mods.insert(
                name,
                Pin {
                    version: v,
                    enabled: true,
                },
            );
        }
        Err("too many dependencies")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn release_identity_and_url() {
        let entry = |url: &str| json!({"releases":[{"version":"1.2.3","sha1":"a".repeat(40),"download_url":url}]});
        assert!(release(&entry("/download/test/abc"), "1.2.3").is_ok());
        for url in ["//example.com", "/download/../login", "/download/a?user=x"] {
            assert!(release(&entry(url), "1.2.3").is_err());
        }
        assert!(release(&entry("/download/test/abc"), "1.2.4").is_err());
    }

    #[tokio::test]
    async fn cancel_partial_download() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let snapshot = root.join("snapshot");
        for dir in [
            "snapshot",
            "snapshot/servers",
            "objects",
            "transactions",
            "catalogs",
        ] {
            fs::create_dir(root.join(dir)).unwrap();
        }
        let conf =
            json!({"servers_root":"servers","fsm_data_dir":"data","sq_lite_database_file":"db"});
        atomic(&snapshot.join("conf.json"), &conf).unwrap();
        let worker = open(root).unwrap();
        let mut events = worker.progress.subscribe();
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let cancel = worker.cancel.clone();
        let upstream = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0; 2048];
            socket.read_exact(&mut request[..4]).await.unwrap();
            socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\npart")
                .await
                .unwrap();
            events.wait_for(|e| e["bytes"] == 4).await.unwrap();
            cancel.send_replace(true);
            std::future::pending::<()>().await;
        });
        let client = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap();
        let result = worker.download("1", client.get(url), None).await;
        assert_eq!(result.unwrap_err(), CANCEL);
        assert_eq!(fs::read_dir(root.join("objects")).unwrap().count(), 0);
        upstream.abort();
    }
}
