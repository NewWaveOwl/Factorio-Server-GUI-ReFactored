use super::{
    Error, Result, crypto,
    network::{Peer, Policy},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
mod requests;
mod users;

#[derive(Clone, Serialize, Deserialize)]
pub struct Account {
    pub hash: String,
    pub role: String,
    pub banned: bool,
    pub temporary: bool,
    otp: Option<String>,
    last_step: u64,
}
impl Account {
    pub fn new(role: &str, hash: String) -> Self {
        Self {
            hash,
            role: role.into(),
            banned: false,
            temporary: false,
            otp: None,
            last_step: 0,
        }
    }
}

#[derive(Clone)]
struct Session {
    // Independent of the cookie and its digest. Used only to identify changes.
    public_id: String,
    name: Option<String>,
    expires: u64,
    peer: Peer,
}

pub struct Actor {
    pub name: String,
    pub role: String,
    pub session_id: String,
}

#[derive(Clone)]
struct Enrollment {
    secret: String,
    expires: u64,
    peer: Peer,
    name: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Profile {
    pub policy: Policy,
    pub accounts: BTreeMap<String, Account>,
    pub setup: Option<String>,
    #[serde(default)]
    pub locales: BTreeMap<String, Value>,
    requests: BTreeMap<String, requests::Request>,
    #[serde(skip)]
    sessions: BTreeMap<String, Session>,
    #[serde(skip)]
    enrollments: BTreeMap<String, Enrollment>,
}

pub struct Context<'a> {
    pub id: &'a str,
    pub peer: &'a Peer,
    pub session: &'a str,
    pub key: &'a crypto::Key,
    pub now: u64,
    pub data: &'a Value,
    pub cookie: Option<String>,
    pub listeners: super::network::Listeners,
}

impl Context<'_> {
    pub fn text(&self, key: &str) -> &str {
        self.data[key].as_str().unwrap_or("")
    }
    fn new_password(&self) -> Result<String> {
        let password = self.text("new_password");
        if password != self.text("confirm") {
            return Err(Error::invalid("Passwords do not match"));
        }
        crypto::password(password)
    }
}

pub fn username(input: &str) -> Result<String> {
    let name = input.trim().to_lowercase();
    if name.is_empty() || name.len() > 128 || name.chars().any(char::is_control) {
        return Err(Error::invalid("Invalid account name"));
    }
    Ok(name)
}

impl Profile {
    pub fn fresh(key: String) -> Self {
        Self {
            setup: Some(key),
            ..Self::default()
        }
    }
    pub(super) fn validate_accounts(&self, id: &str, key: &crypto::Key) -> Result<()> {
        let invalid = Error::invalid("Invalid dashboard account or setup state");
        if !crypto::valid_digest(id)
            || self
                .policy
                .viewer
                .as_deref()
                .is_some_and(|hash| !crypto::valid_password(hash))
        {
            return Err(invalid);
        }
        // A fresh dashboard has a one-time setup digest and no users.
        // Legacy imports may have an administrator without an owner.
        if let Some(setup) = &self.setup {
            if !self.accounts.is_empty() || !crypto::valid_digest(setup) {
                return Err(invalid);
            }
        } else if !self
            .accounts
            .values()
            .any(|a| !a.banned && !a.temporary && matches!(a.role.as_str(), "owner" | "admin"))
        {
            return Err(invalid);
        }
        for (name, account) in &self.accounts {
            if username(name)? != *name
                || !matches!(account.role.as_str(), "owner" | "admin" | "viewer")
                || !crypto::valid_password(&account.hash)
            {
                return Err(invalid);
            }
            if let Some(secret) = &account.otp {
                crypto::authenticator(key, &format!("{id}:{name}"), secret)?;
            }
        }
        Ok(())
    }
    pub fn actor(&self, ctx: &Context) -> Result<Actor> {
        let session = self
            .sessions
            .get(ctx.session)
            .filter(|s| s.expires > ctx.now && s.peer == *ctx.peer)
            .ok_or(Error::DENIED)?;
        let (name, role) = match &session.name {
            None => (String::new(), "viewer".into()),
            Some(name) => {
                let account = self
                    .accounts
                    .get(name)
                    .filter(|a| !a.banned && !a.temporary)
                    .ok_or(Error::DENIED)?;
                (name.clone(), account.role.clone())
            }
        };
        Ok(Actor {
            name,
            role,
            session_id: session.public_id.clone(),
        })
    }

    fn issue(&mut self, ctx: &mut Context, name: Option<String>) -> Result<Value> {
        self.sessions.remove(ctx.session);
        let token = crypto::token();
        self.sessions.insert(
            ctx.peer.session_key(&token),
            Session {
                public_id: crypto::token(),
                peer: ctx.peer.clone(),
                name,
                expires: ctx.now + 3600,
            },
        );
        ctx.cookie = Some(token);
        Ok(json!({"signed_in":true}))
    }

    pub fn act(&mut self, ctx: &mut Context, action: &str) -> Result<Value> {
        self.sessions.retain(|_, s| s.expires > ctx.now);
        self.enrollments.retain(|_, s| s.expires > ctx.now);
        self.expire(ctx.now);
        match action {
            "setup" => {
                if !ctx.peer.local()
                    || !self.accounts.is_empty()
                    || self.setup.as_ref() != Some(&crypto::digest(ctx.text("setup_key")))
                {
                    return Err(Error::DENIED);
                }
                self.accounts.insert(
                    username(ctx.text("username"))?,
                    Account::new("owner", ctx.new_password()?),
                );
                self.setup = None;
                return Ok(json!({"created":true}));
            }
            "login" => return self.login(ctx),
            "view" => {
                if self.setup.is_some()
                    || ctx.peer.http_admin
                    || (!ctx.peer.local()
                        && self.policy.mode != "everyone"
                        && !self.policy.shares_viewer())
                    || self
                        .policy
                        .viewer
                        .as_ref()
                        .is_some_and(|h| !crypto::matches(h, ctx.text("password")))
                {
                    return Err(Error::DENIED);
                }
                return self.issue(ctx, None);
            }
            "logout" => {
                self.sessions.remove(ctx.session);
                ctx.cookie = Some(String::new());
                return Ok(json!({"signed_out":true}));
            }
            _ => {}
        }
        let Actor {
            name: actor, role, ..
        } = self.actor(ctx)?;
        match action {
            "request" if actor.is_empty() => return self.submit(ctx),
            "track" => return self.track(ctx),
            "password" if !actor.is_empty() => {
                self.confirm(ctx, &actor)?;
                let hash = ctx.new_password()?;
                self.accounts.get_mut(&actor).unwrap().hash = hash;
                self.revoke(&actor);
                return Ok(json!({"sign_in_again":true}));
            }
            _ => {}
        }
        if role != "owner" && role != "admin" {
            return Err(Error::DENIED);
        }
        match action {
            "admin" => Ok(self.admin(ctx)),
            "locale" => {
                self.confirm(ctx, &actor)?;
                self.upload(ctx)
            }
            "verify" => self.verify(ctx, &actor),
            "decide" | "member" | "policy" => {
                self.confirm(ctx, &actor)?;
                match action {
                    "decide" => self.decide(ctx, &actor),
                    "member" => self.member(ctx, &actor, &role),
                    _ => {
                        if !ctx.peer.local() {
                            return Err(Error::DENIED);
                        }
                        self.policy = self.policy.update(ctx)?;
                        self.sessions.clear();
                        self.enrollments.clear();
                        Ok(json!({"sign_in_again":true}))
                    }
                }
            }
            _ => Err(Error::DENIED),
        }
    }

    fn confirm(&self, ctx: &Context, actor: &str) -> Result<()> {
        if !crypto::matches(&self.accounts[actor].hash, ctx.text("current_password")) {
            return Err(Error::DENIED);
        }
        Ok(())
    }

    fn login(&mut self, ctx: &mut Context) -> Result<Value> {
        let name = username(ctx.text("username"))?;
        let account = self
            .accounts
            .get_mut(&name)
            .filter(|a| !a.banned)
            .ok_or(Error::DENIED)?;
        if !crypto::matches(&account.hash, ctx.text("password")) {
            return Err(Error::DENIED);
        }
        if !ctx.peer.local()
            && (ctx.peer.http_admin || self.policy.mode == "admins")
            && account.role == "viewer"
        {
            return Err(Error::DENIED);
        }
        let replacement = if account.temporary {
            if ctx.text("new_password").is_empty() {
                return Ok(json!({"change_required":true}));
            }
            if ctx.text("new_password") == ctx.text("password") {
                return Err(Error::invalid("Choose a different password"));
            }
            Some(ctx.new_password()?)
        } else {
            None
        };
        if self.policy.two_factor {
            let scope = format!("{}:{name}", ctx.id);
            let secret = if let Some(otp) = &account.otp {
                otp.clone()
            } else if ctx.text("challenge").is_empty() {
                let challenge = crypto::token();
                let bytes = crypto::random::<20>();
                let secret = crypto::seal(ctx.key, &scope, &bytes)?;
                self.enrollments.retain(|_, e| e.name != name);
                self.enrollments.insert(
                    crypto::digest(&challenge),
                    Enrollment {
                        secret,
                        expires: ctx.now + 300,
                        peer: ctx.peer.clone(),
                        name,
                    },
                );
                return Ok(
                    json!({"challenge":challenge,"change_required":account.temporary,"enroll":data_encoding::BASE32_NOPAD.encode(&bytes)}),
                );
            } else {
                self.enrollments
                    .get(&crypto::digest(ctx.text("challenge")))
                    .filter(|e| e.peer == *ctx.peer && e.name == name)
                    .ok_or(Error::DENIED)?
                    .secret
                    .clone()
            };
            if ctx.text("otp").is_empty() {
                return Ok(json!({"otp_required":true,"change_required":account.temporary}));
            }
            if ctx.now / 30 <= account.last_step {
                return Err(Error::DENIED);
            }
            crypto::check_otp(ctx.key, &scope, &secret, ctx.text("otp"), ctx.now)?;
            account.otp = Some(secret);
            account.last_step = ctx.now / 30;
            self.enrollments.retain(|_, e| e.name != name);
        }
        if let Some(hash) = replacement {
            account.hash = hash;
            account.temporary = false;
        }
        self.issue(ctx, Some(name))
    }
}
