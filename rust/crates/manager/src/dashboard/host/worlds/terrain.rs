//! Only resolved terrain inputs determine pixels. The separate creation
//! binding still covers the session, all rules, raw edits and selected pack.
use super::*;

// Compare queued requests without waiting for the generator mutex. This
// scheduling hint never authorizes cache hits or world creation. The resolved
// settings and verified game inputs below still decide those independently.
pub(super) fn batch_key(data: &Value) -> String {
    let mut draft = data["draft"].clone();
    if let Some(settings) = draft.get_mut("settings").and_then(Value::as_object_mut) {
        settings.remove("seed");
        settings.remove("peaceful_mode");
    }
    let mut custom = data["custom"].clone();
    if let Some(fields) = custom.as_object_mut() {
        fields.remove("peaceful_mode");
        if fields.is_empty() {
            custom = Value::Null;
        }
    }
    crypto::digest(
        &json!([
            draft,
            custom,
            data["preset"],
            data["exchange"],
            data["new_server"],
            data["vanilla"],
            data["pack"],
            data["startup"]
        ])
        .to_string(),
    )
}

pub(super) struct Terrain<'a> {
    plan: &'a prepare::Plan<'a>,
    config: &'a options::Config,
    draft: &'a Draft,
    code: Option<&'a str>,
    settings: Value,
}

impl<'a> Terrain<'a> {
    pub fn new(
        plan: &'a prepare::Plan<'a>,
        config: &'a options::Config,
        draft: &'a Draft,
        code: Option<&'a str>,
    ) -> Result<Self> {
        let mut settings: Value = serde_json::from_slice(&config.settings)?;
        // Peaceful mode changes attack behaviour, not the placement of nests.
        settings
            .as_object_mut()
            .ok_or(Error::invalid(INVALID))?
            .remove("peaceful_mode");
        Ok(Self {
            plan,
            config,
            draft,
            code,
            settings,
        })
    }

    pub fn entry(&self, seed: u32) -> map_cache::Entry<'a> {
        let mut settings = self.settings.clone();
        settings["seed"] = seed.into();
        let key = json!([
            "terrain-v2",
            self.plan.identity,
            self.draft.planet,
            settings,
            self.code
        ]);
        map_cache::Entry::new(self.plan.host, "preview", &key)
    }

    pub fn render(
        &self,
        engine: &Instance,
        run: &Path,
        reply: &mut worker::Reply,
        issue: impl FnOnce(String) -> Result<Value>,
    ) -> Result<Value> {
        let seed = self.draft.settings.seed;
        // Factorio steps by two. Never approach the wrapping end of the u32 range.
        let batch = self.plan.data["warm"] == true && self.code.is_none() && seed <= u32::MAX - 8;
        let first = format!("{seed}.png");
        let mut issue = Some(issue);
        let mut sent = None;
        let mut failure = None;
        let result = engine.preview(
            &self.config.settings,
            self.config.rules.as_deref(),
            &self.draft.planet,
            self.code,
            batch.then_some(seed),
            || {
                if reply.cancelled() {
                    return true;
                }
                if let Some(start) = sent {
                    // Bound background work, including when a mod hangs after the first seed.
                    return self.plan.host.superseded(seed, &reply.terrain)
                        || Instant::now().duration_since(start) >= Duration::from_secs(3);
                }
                if batch
                    && run.join(&first).is_file()
                    && let Ok(png) = map::preview_image(run, &first)
                    && let Some(issue) = issue.take()
                {
                    // The PNG decoder must see a complete image before it is shared.
                    match issue(encode(png)) {
                        Ok(value) => {
                            reply.send(Ok(value));
                            sent = Some(Instant::now());
                        }
                        Err(err) => {
                            failure = Some(err);
                            return true;
                        }
                    }
                }
                false
            },
        );
        if let Some(err) = failure {
            return Err(err);
        }
        // Stopping speculative work after delivery is a successful foreground
        // render. The runtime reaped the child and released its lease. Keep
        // the working mods for verification on reuse, never the partial batch.
        if sent.is_some()
            && result
                .as_ref()
                .is_err_and(|e| e.kind() == std::io::ErrorKind::Interrupted)
        {
            return Ok(Value::Null);
        }
        result.map_err(|_| {
            Error::invalid(if self.code.is_some() {
                "Invalid exchange string"
            } else {
                "Preview failed"
            })
        })?;
        if reply.cancelled() {
            return Ok(json!({"cancelled":true}));
        }
        let value = if let Some(issue) = issue {
            let png = if batch {
                map::preview_image(run, &first)?
            } else {
                map::image(run)?
            };
            issue(encode(png))?
        } else {
            Value::Null
        };
        if batch && self.plan.verify().is_ok() {
            let extra = [seed + 2, seed + 4, seed + 6]
                .into_iter()
                .filter_map(|next| {
                    let png = map::preview_image(run, &format!("{next}.png")).ok()?;
                    Some((self.entry(next), encode(png)))
                });
            self.plan.host.maps.prefetch(extra);
        }
        Ok(value)
    }
}

fn encode(png: Vec<u8>) -> String {
    format!("data:image/png;base64,{}", STANDARD.encode(png))
}
