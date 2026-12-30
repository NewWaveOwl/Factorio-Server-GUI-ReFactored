use super::{
    Error, Result,
    access::{Account, Profile, username},
    catalog::{Instance, Summary},
    crypto,
};
use crate::{inspect::files, tree};
use serde_json::{Value, json};
use sqlx::{ConnectOptions, Connection, SqliteConnection, sqlite::SqliteConnectOptions};
use std::{collections::BTreeMap, fs, path::Path};

pub struct Store {
    pub db: SqliteConnection,
    pub key: crypto::Key,
    pub order: Vec<String>,
    pub instances: BTreeMap<String, Instance>,
    _lock: fs::File,
}

pub(super) fn options(dir: &Path) -> SqliteConnectOptions {
    SqliteConnectOptions::new()
        .filename(dir.join("manager.sqlite"))
        .pragma("trusted_schema", "OFF")
        .pragma("secure_delete", "ON")
}

pub async fn initialize(
    dir: &Path,
    lab: Option<&Path>,
    cache: Option<&Path>,
    icons: bool,
) -> Result<Value> {
    let mut setup = None;
    let instances = if let Some(lab) = lab {
        super::catalog::read(lab, dir, cache, icons).await?
    } else {
        let key = crypto::token();
        let profile = Profile::fresh(crypto::digest(&key));
        setup = Some(key);
        vec![Instance {
            summary: Summary::local(),
            icons: Default::default(),
            profile,
        }]
    };
    let builder = fs::DirBuilder::new();
    #[cfg(unix)]
    let builder = {
        let mut builder = builder;
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
        builder
    };
    builder
        .create(dir)
        .map_err(|_| Error::invalid("Use a new private state directory"))?;
    let key = crypto::random::<32>();
    fs::write(dir.join("manager.key"), key)?;
    let mut db = options(dir).create_if_missing(true).connect().await?;
    let mut tx = db.begin().await?;
    sqlx::raw_sql(
        "CREATE TABLE instances(id TEXT PRIMARY KEY, summary TEXT NOT NULL, profile TEXT NOT NULL);
        CREATE TABLE audit(at INTEGER, instance TEXT, actor TEXT, action TEXT, outcome INTEGER, detail TEXT);
        PRAGMA user_version=1;",
    )
    .execute(&mut *tx)
    .await?;
    let mut ids = Vec::new();
    for instance in instances {
        let id = crypto::token();
        sqlx::query("INSERT INTO instances VALUES(?,?,?)")
            .bind(&id)
            .bind(serde_json::to_string(&instance.summary)?)
            .bind(serde_json::to_string(&instance.profile)?)
            .execute(&mut *tx)
            .await?;
        if !instance.icons.ids.is_empty() {
            fs::write(
                dir.join(format!("{id}.icons.json")),
                serde_json::to_vec(&instance.icons)?,
            )?;
        }
        ids.push(id);
    }
    tx.commit().await?;
    db.close().await?;
    Ok(json!({"instances":ids,"setup_key":setup,"sharing":"private"}))
}

// Offline commands must take the same lock without connecting SQLite to the source.
pub(super) fn lock_state(dir: &Path) -> Result<(fs::File, crypto::Key)> {
    let file = files::file(dir, "manager.key", "missing key")?;
    // Windows locks also block reads through other handles.
    let key = fs::read(&file)?.try_into().map_err(|_| Error::INTERNAL)?;
    let lock = fs::File::open(file)?;
    lock.try_lock()
        .map_err(|_| Error::invalid("Stop the dashboard before recovery or restart"))?;
    Ok((lock, key))
}

impl Store {
    pub async fn open(dir: &Path) -> Result<Self> {
        let dir = tree::source(dir)?;
        let (lock, key) = lock_state(&dir)?;
        files::file(&dir, "manager.sqlite", "missing state")?;
        let mut db = options(&dir).connect().await?;
        let version: i64 = sqlx::query_scalar("PRAGMA user_version")
            .fetch_one(&mut db)
            .await?;
        if version != 1 {
            return Err(Error::INTERNAL);
        }
        let rows: Vec<(String, String, String)> =
            sqlx::query_as("SELECT id,summary,profile FROM instances ORDER BY rowid")
                .fetch_all(&mut db)
                .await?;
        let order = rows.iter().map(|(id, _, _)| id.clone()).collect();
        let mut instances = BTreeMap::new();
        for (id, data, state) in rows {
            let icons =
                files::json(&dir, &format!("{id}.icons.json"), "No icon cache").unwrap_or_default();
            instances.insert(
                id,
                Instance {
                    summary: serde_json::from_str(&data)?,
                    icons,
                    profile: serde_json::from_str(&state)?,
                },
            );
        }
        Ok(Self {
            db,
            key,
            order,
            instances,
            _lock: lock,
        })
    }

    pub async fn save(
        &mut self,
        id: &str,
        next: Profile,
        actor: &str,
        action: &str,
        status: u16,
        detail: Value,
    ) -> Result<()> {
        let mut tx = self.db.begin().await?;
        let profile = serde_json::to_string(&next)?;
        if sqlx::query("UPDATE instances SET profile=? WHERE id=?")
            .bind(profile)
            .bind(id)
            .execute(&mut *tx)
            .await?
            .rows_affected()
            != 1
        {
            return Err(Error::INTERNAL);
        }
        sqlx::query("INSERT INTO audit VALUES(?,?,?,?,?,?)")
            .bind(super::now() as i64)
            .bind(id)
            .bind(actor)
            .bind(action)
            .bind(i64::from(status))
            .bind(detail.to_string())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        self.instances.get_mut(id).ok_or(Error::DENIED)?.profile = next;
        Ok(())
    }

    pub async fn recover(&mut self, data: Value) -> Result<Value> {
        let text = |key: &str| data[key].as_str().ok_or(Error::DENIED);
        let id = text("instance")?;
        let name = username(text("username")?)?;
        let mut profile = self.instances.get(id).ok_or(Error::DENIED)?.profile.clone();
        let operator = username(text("operator")?)?;
        if text("password")? != text("confirm")? {
            return Err(Error::invalid("Passwords do not match"));
        }
        let account = Account::new("owner", crypto::password(text("password")?)?);
        profile.accounts.insert(name.clone(), account);
        profile.setup = None;
        profile.policy.mode = "private".into();
        profile.retire_requests();
        self.save(
            id,
            profile,
            &operator,
            "local-recovery",
            200,
            json!({"account":name}),
        )
        .await?;
        Ok(json!({"recovered":true,"sharing":"private"}))
    }
}
