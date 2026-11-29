use bevy::prelude::Resource;
use city_planner_rules::frontier_city::{Action, City, MAX_CITIES, Settings};
use city_planner_rules::frontier_city::career::Progress;
use city_planner_rules::frontier_city::challenge::Tier;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{path::PathBuf, sync::Mutex, thread::JoinHandle, time::Duration};

fn local_port() -> Result<u16, String> {
    use std::io::Read;
    #[derive(Deserialize)]
    struct Host { port: Option<u16> }
    let file = match std::fs::File::open(".local/frontier-city/host.json") {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(38176),
        Err(e) => return Err(e.to_string()),
    };
    let record: Host = serde_json::from_reader(file.take(4096)).map_err(|_| "Invalid local city host receipt.")?;
    let port = record.port.unwrap_or(38176);
    if !(38176..=38199).contains(&port) { return Err("Invalid local city port.".into()); }
    Ok(port)
}
const DATABASE: &str = "swg-frontier-city-v1";

#[derive(Clone)]
pub struct Realm { url: String, database: String, credential_prefix: String }

impl Realm {
    pub fn open() -> Result<Self, String> {
        let configured = std::env::var("SWG_CITY_REALM_URL").unwrap_or_default();
        if configured.is_empty() {
            let database = poc_client::frontend::client_control::enabled().then(|| std::env::var("SWG_CITY_PLAYTEST_DATABASE").ok()).flatten()
                .filter(|name| name.len() <= 56 && name.starts_with("swg-frontier-city-test-")
                    && name.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-'))
                .unwrap_or_else(|| DATABASE.into());
            return Ok(Self { url: format!("http://127.0.0.1:{}",local_port()?), database, credential_prefix: String::new() });
        }
        let parsed = reqwest::Url::parse(&configured).map_err(|_| "Enter a valid shared realm HTTPS URL.")?;
        if parsed.scheme() != "https" || parsed.host_str().is_none() || !parsed.username().is_empty()
            || parsed.password().is_some() || parsed.path() != "/" || parsed.query().is_some() || parsed.fragment().is_some()
        { return Err("Enter the shared realm's HTTPS origin.".into()); }
        let url = parsed.origin().ascii_serialization();
        let digest = format!("{:x}", Sha256::digest(url.as_bytes()));
        Ok(Self { url, database: DATABASE.into(), credential_prefix: format!("{}-", &digest[..32]) })
    }

    pub fn local(&self) -> bool { self.credential_prefix.is_empty() }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Handoff { handoff: String, publishable_key: String, user: String }

impl Handoff {
    pub fn read() -> Option<Self> {
        use std::io::Read;
        if std::env::var_os("SWG_CITY_HANDOFF_PIPE").is_none() { return None; }
        let mut bytes = Vec::new();
        std::io::stdin().lock().take(4097).read_to_end(&mut bytes).ok()?;
        if bytes.len() > 4096 { return None; }
        serde_json::from_slice(&bytes).ok()
    }
}

pub struct Projection {
    pub id: u32,
    pub revision: u32,
    pub owner: bool,
    pub city: City,
    pub career: Option<Progress>,
}

pub enum Request {
    Read,
    Map,
    Charter(city_planner_rules::frontier_city::planner::Charter),
    Create(Settings),
    Act(u32, u32, Action),
    StartChallenge(Tier),
    Standings,
    PublishChallenge(u32),
    LinkDiscord(Handoff),
}

#[derive(Deserialize)]
pub struct Standing {
    pub tier: u8,
    pub discord: bool,
    pub place: u8,
    pub display: String,
    pub points: u32,
    pub residents: u32,
}

pub type MapCity = (String, String, i32, i32, u8);

pub struct Reply {
    pub map: Option<Result<Vec<MapCity>, String>>,
    pub identity: String,
    pub cities: Vec<Projection>,
    pub action_error: Option<String>,
    pub new_city: Option<String>,
    pub new_challenge: Option<Tier>,
    pub standings: Option<Vec<Standing>>,
    pub discord: Option<Option<String>>,
    pub published: bool,
}

#[derive(Resource, Default)]
pub struct Network {
    worker: Mutex<Option<JoinHandle<Result<Reply, String>>>>,
    pub busy: bool,
}

impl Network {
    pub fn submit(&mut self, root: PathBuf, profile: String, realm: Realm, request: Request) {
        if self.busy { return; }
        self.busy = true;
        *self.worker.get_mut().unwrap() = Some(std::thread::spawn(move || {
            tokio::runtime::Builder::new_current_thread().enable_all().build()
                .map_err(|_| "City runtime unavailable.")?
                .block_on(run(root, profile, realm, request))
        }));
    }

    pub fn poll(&mut self) -> Option<Result<Reply, String>> {
        let worker = self.worker.get_mut().unwrap();
        if !worker.as_ref().is_some_and(JoinHandle::is_finished) { return None; }
        self.busy = false;
        Some(worker.take().unwrap().join().unwrap_or_else(|_| Err("City transport worker stopped.".into())))
    }
}

#[derive(Deserialize)]
struct Identity {
    identity: String,
    token: String,
}

#[derive(Deserialize)]
struct Sql<Row> { rows: Vec<Row> }

async fn run(root: PathBuf, profile: String, realm: Realm, request: Request) -> Result<Reply, String> {
    let http = reqwest::Client::builder().timeout(Duration::from_secs(4))
        .redirect(reqwest::redirect::Policy::none()).no_proxy().build()
        .map_err(|_| "Cannot initialize the city connection.")?;
    let account = credential(&root, &profile, &realm, &http).await?;
    let database = format!("{}/v1/database/{}", realm.url, realm.database);
    let mut action_error = None;
    let mut new_city = None;
    let mut new_challenge = None;
    let mut published = false;
    let load_standings = matches!(&request, Request::Standings | Request::PublishChallenge(_));
    let load_discord = matches!(&request, Request::Standings | Request::LinkDiscord(_));
    let load_map = matches!(request, Request::Map);
    let reducer = match request {
        Request::Read | Request::Map | Request::Standings => None,
        Request::Charter(doc) => {
            new_city=Some(doc.name.clone());
            Some(("import_charter",serde_json::json!([serde_json::to_string(&doc).map_err(|_|"Cannot encode charter")?])))
        }
        Request::Create(settings) => {
            let payload = serde_json::to_string(&settings).map_err(|_| "Cannot encode city settings.")?;
            new_city = Some(settings.name);
            Some(("create_city", serde_json::json!([payload])))
        }
        Request::Act(id, revision, action) => {
            let payload = serde_json::to_string(&action).map_err(|_| "Cannot encode city action.")?;
            Some(("act", serde_json::json!([id, revision, payload])))
        }
        Request::StartChallenge(tier) => {
            new_challenge = Some(tier);
            Some(("start_challenge", serde_json::json!([tier.code()])))
        }
        Request::PublishChallenge(id) => Some(("publish_challenge", serde_json::json!([id]))),
        Request::LinkDiscord(proof) => {
            let response = http.post(format!("{database}/call/link_challenge_discord"))
                .bearer_auth(&account.token).header("Content-Type", "application/json")
                .timeout(Duration::from_secs(10))
                .body(serde_json::json!([proof.handoff, proof.publishable_key, proof.user]).to_string()).send().await;
            let mut verified = false;
            if let Ok(response) = response && response.status().is_success()
                && let Ok(bytes) = body(response, 2048).await
            {
                verified = serde_json::from_slice::<String>(&bytes).is_ok_and(|message| message.is_empty());
            }
            if !verified { action_error = Some("Discord sign-in could not be verified. Challenges are still playable.".into()); }
            None
        }
    };
    if let Some((reducer, args)) = reducer {
        let response = http.post(format!("{database}/call/{reducer}"))
            .bearer_auth(&account.token).header("Content-Type", "application/json")
            .body(args.to_string()).send().await;
        match response {
            Ok(response) if response.status().is_success() => { published = reducer == "publish_challenge"; }
            Ok(response) if matches!(response.status().as_u16(), 400 | 530) => {
                let bytes = body(response, 2048).await.unwrap_or_default();
                let mut message = String::from_utf8_lossy(&bytes).trim().chars()
                    .filter(|ch| !ch.is_control()).take(240).collect::<String>();
                if let Some(tail) = message.strip_prefix("reducer returned error: ") {
                    message = tail.to_owned();
                }
                action_error = Some(if message.is_empty() { "City action rejected.".into() } else { message });
            }
            _ => action_error = Some("City action outcome was uncertain. Review the refreshed city before retrying.".into()),
        }
        if action_error.is_some() { new_city = None; new_challenge = None; }
    }
    let response = http.post(format!("{database}/sql")).bearer_auth(&account.token)
        .header("Content-Type", "text/plain")
        .body("SELECT id, revision, owner, state, career FROM my_city_careers").send().await
        .map_err(|_| "The selected Frontier Municipal realm is unavailable.")?;
    if !response.status().is_success() {
        if response.status().as_u16() == 400 {
            return Err("The city realm needs the Frontier Municipal careers module.".into());
        }
        return Err(format!("City realm returned HTTP {}.", response.status()));
    }
    let bytes = body(response, 8 * 1024 * 1024).await?;
    type CityRow = (u32, u32, bool, String, String);
    let [Sql { rows }]: [Sql<CityRow>; 1] = serde_json::from_slice(&bytes).map_err(|_| "Unrecognized city realm projection.")?;
    if rows.len() > MAX_CITIES * 2 + Tier::ALL.len() { return Err("City projection exceeds its limit.".into()); }
    let mut cities = Vec::new();
    for (id, revision, owner, state, career) in rows {
        let mut city: City = serde_json::from_str(&state).map_err(|_| "Unsupported city save version.")?;
        city.upgrade_layout()?;
        let career = if career.is_empty() { None }
            else { Some(serde_json::from_str(&career).map_err(|_| "Unsupported career record.")?) };
        cities.push(Projection { id, revision, owner, city, career });
    }
    cities.sort_by_key(|row| row.id);
    let mut standings = None;
    if load_standings {
        match query::<Standing>(&http, &database, &account.token,
            "SELECT tier, discord, place, display, points, residents FROM challenge_leaderboard").await
        {
            Ok(rows) if rows.len() <= 60 => standings = Some(rows),
            _ if action_error.is_none() && !published => action_error = Some("Challenge standings are unavailable.".into()),
            _ => (),
        }
    }
    let discord = if load_discord {
        query::<(String,)>(&http, &database, &account.token, "SELECT display FROM my_challenge_discord").await
            .ok().map(|rows| rows.into_iter().next().map(|(display,)| display))
    } else { None };
    let map = if load_map { Some(query(&http, &database, &account.token, "SELECT name, planet, east, north, tier FROM charter_map").await) } else { None };
    Ok(Reply { map, identity: account.identity, cities, action_error, new_city, new_challenge, standings, discord, published })
}

async fn query<Row: serde::de::DeserializeOwned>(http: &reqwest::Client, database: &str, token: &str,
    sql: &'static str,
) -> Result<Vec<Row>, String> {
    let response = http.post(format!("{database}/sql")).bearer_auth(token)
        .header("Content-Type", "text/plain").body(sql).send().await.map_err(|_| "Challenge query unavailable.")?;
    if !response.status().is_success() { return Err("Challenge query unavailable.".into()); }
    let bytes = body(response, 32768).await?;
    let [Sql { rows }]: [Sql<Row>; 1] = serde_json::from_slice(&bytes).map_err(|_| "Invalid challenge rows.")?;
    Ok(rows)
}

async fn body(mut response: reqwest::Response, limit: usize) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "City response interrupted.")? {
        if chunk.len() > limit - bytes.len() { return Err("City response exceeds its size limit.".into()); }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

#[cfg(windows)]
async fn credential(root: &std::path::Path, profile: &str, realm: &Realm, http: &reqwest::Client) -> Result<Identity, String> {
    use poc_client::addon_secrets::{self as windows, SecretToken};
    use std::io::{Read, Write};
    let local = root.join(".local");
    for (parent, name) in [(root, ".local"), (local.as_path(), "frontier-city")] {
        match std::fs::create_dir(parent.join(name)) {
            Ok(()) => (),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (),
            Err(_) => return Err("Cannot open city identity storage.".into()),
        }
        let directory = poc_client::snapshot::disk::confined(parent, name)?;
        if !directory.is_dir() { return Err("City identity storage is not a directory.".into()); }
    }
    let storage = local.join("frontier-city");
    let name = format!("identity-{}{profile}.dpapi", realm.credential_prefix);
    let path = storage.join(&name);
    let read = || -> Result<Identity, String> {
        let file = poc_client::snapshot::disk::confined(&storage, &name)?;
        let mut bytes = Vec::new();
        std::fs::File::open(file).map_err(|_| "City identity unavailable.")?
            .take(16385).read_to_end(&mut bytes).map_err(|_| "City identity unreadable.")?;
        if bytes.len() > 16384 { return Err("City identity exceeds its limit.".into()); }
        let clear = windows::unprotect(&bytes).map_err(|_| "City identity could not be unlocked.")?;
        serde_json::from_slice(clear.expose()).map_err(|_| "Invalid saved city identity.".into())
    };
    match path.symlink_metadata() {
        Ok(_) => return read(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
        Err(_) => return Err("City identity is inaccessible.".into()),
    }
    let response = http.post(format!("{}/v1/identity", realm.url)).send().await
        .map_err(|_| "City realm unavailable. Start it from the launcher.")?;
    if !response.status().is_success() { return Err("City realm could not issue an identity.".into()); }
    let bytes = body(response, 8192).await?;
    let account: Identity = serde_json::from_slice(&bytes).map_err(|_| "Unexpected city identity response.")?;
    let protected = windows::protect(&SecretToken::from_bytes(bytes)).map_err(|_| "Cannot protect the city identity.")?;
    let stage = storage.join(format!(".identity-{profile}-{}.tmp", std::process::id()));
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&stage)
        .map_err(|_| "Cannot stage the city identity.")?;
    let saved = (|| {
        file.write_all(&protected)?;
        file.sync_all()?;
        drop(file);
        std::fs::hard_link(&stage, &path)
    })();
    let _ = std::fs::remove_file(stage);
    match saved {
        Ok(()) => Ok(account),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => read(),
        Err(_) => Err("Cannot save the city identity.".into()),
    }
}

#[cfg(unix)]
async fn credential(root: &std::path::Path, profile: &str, realm: &Realm, http: &reqwest::Client) -> Result<Identity, String> {
    use std::{fs, io::{Read, Write}, os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt}};
    let base = root.join(".local");
    fs::create_dir_all(&base).map_err(|e| e.to_string())?;
    let storage = base.join("frontier-city").join("identities");
    fs::DirBuilder::new().recursive(true).mode(0o700).create(&storage).map_err(|e| e.to_string())?;
    let storage = poc_client::snapshot::disk::confined(root, ".local/frontier-city/identities")?;
    if fs::metadata(&storage).map_err(|e| e.to_string())?.permissions().mode() & 0o077 != 0 {
        return Err("City identity directory must be private to the current user (mode 0700).".into());
    }
    let name = format!("identity-{}{profile}.json", realm.credential_prefix);
    let path = storage.join(&name);
    let read = || -> Result<Identity, String> {
        let file = fs::File::open(poc_client::snapshot::disk::confined(&storage, &name)?).map_err(|e| e.to_string())?;
        let meta = file.metadata().map_err(|e| e.to_string())?;
        if !meta.is_file() || meta.len() > 8192 || meta.permissions().mode() & 0o077 != 0 {
            return Err("City identity file must be private to the current user (mode 0600).".into());
        }
        serde_json::from_reader(file.take(8193)).map_err(|_| "Invalid saved city identity.".into())
    };
    match path.symlink_metadata() {
        Ok(_) => return read(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
        Err(e) => return Err(e.to_string()),
    }
    let response = http.post(format!("{}/v1/identity", realm.url)).send().await.map_err(|_| "City realm unavailable.")?;
    if !response.status().is_success() { return Err("City realm could not issue an identity.".into()); }
    let bytes = body(response,8192).await?;
    let account: Identity = serde_json::from_slice(&bytes).map_err(|_| "Invalid city identity response.")?;
    let stage = storage.join(format!(".{name}-{}.tmp",std::process::id()));
    let mut file = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&stage).map_err(|e| e.to_string())?;
    let result = (|| { file.write_all(&bytes)?; file.sync_all()?; fs::hard_link(&stage,&path) })();
    let _ = fs::remove_file(stage);
    match result {
        Ok(()) => Ok(account),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => read(),
        Err(e) => Err(e.to_string()),
    }
}
