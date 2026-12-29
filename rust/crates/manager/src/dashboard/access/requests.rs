use super::*;

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Request {
    name: String,
    requester: String,
    hash: String,
    signature: Vec<u8>,
    status: String,
    expires: u64,
    attempts: u8,
    reviewer: Option<String>,
}
impl Request {
    fn pending(&self) -> bool {
        matches!(self.status.as_str(), "pending" | "verified")
    }
    fn finish(&mut self, status: &str) {
        self.status = status.into();
        self.signature.clear();
        self.hash.clear();
    }
}

impl Profile {
    pub fn audit_detail(&self, ctx: &Context, action: &str) -> Value {
        let request = match action {
            "request" => self
                .requests
                .iter()
                .find(|(_, r)| r.requester == ctx.session && r.pending()),
            "verify" | "decide" => self.requests.get_key_value(ctx.text("request")),
            _ => None,
        };
        if let Some((id, r)) = request {
            return json!({"request":id,"account":r.name,"state":r.status});
        }
        let account = username(ctx.text("username"))
            .ok()
            .filter(|n| self.accounts.contains_key(n));
        match action {
            "member" => {
                let operation = match ctx.text("operation") {
                    op @ ("create" | "reset" | "ban" | "reinstate" | "role" | "remove") => op,
                    _ => "invalid",
                };
                json!({"account":account,"operation":operation})
            }
            "setup" | "login" => json!({"account":account}),
            "policy" => json!({"mode":self.policy.mode,"two_factor":self.policy.two_factor,
                "viewer_password":self.policy.viewer.is_some()}),
            _ => Value::Null,
        }
    }

    pub fn retire_requests(&mut self) {
        self.requests.clear()
    }
    pub(super) fn expire(&mut self, now: u64) {
        for r in self.requests.values_mut() {
            if r.pending() && now >= r.expires {
                r.finish("expired")
            }
        }
        self.requests.retain(|_, r| now < r.expires + 3600);
    }
    pub(super) fn cancel_reviews(&mut self, name: &str) {
        for r in self.requests.values_mut() {
            if r.pending() && r.reviewer.as_deref() == Some(name) {
                r.finish("declined")
            }
        }
    }
    pub(super) fn ensure_available(&self, name: &str) -> Result<()> {
        if self.accounts.contains_key(name)
            || self
                .requests
                .values()
                .any(|r| r.pending() && r.name == name)
        {
            return Err(Error::invalid("Username unavailable"));
        }
        Ok(())
    }
    pub(super) fn queue(&self) -> Vec<Value> {
        self.requests.iter().filter(|(_,r)|r.pending()).map(|(id,r)|json!({
            "id":id,"name":r.name,"status":r.status,"expires":r.expires,"reviewer":r.reviewer
        })).collect()
    }
    pub(super) fn submit(&mut self, ctx: &Context) -> Result<Value> {
        let name = username(ctx.text("username"))?;
        self.ensure_available(&name)?;
        if self
            .requests
            .values()
            .any(|r| r.requester == ctx.session && r.pending())
        {
            return Err(Error::invalid("Request already pending"));
        }
        self.requests.retain(|_, r| r.requester != ctx.session);
        let id = crypto::token();
        let code = crypto::code();
        self.requests.insert(
            id.clone(),
            Request {
                name,
                requester: ctx.session.to_owned(),
                hash: ctx.new_password()?,
                signature: crypto::sign(ctx.key, &id, &code),
                status: "pending".into(),
                expires: ctx.now + 900,
                attempts: 0,
                reviewer: None,
            },
        );
        Ok(json!({"code":code,"expires":ctx.now+900}))
    }
    pub(super) fn track(&self, ctx: &Context) -> Result<Value> {
        let request = self
            .requests
            .values()
            .filter(|r| r.requester == ctx.session)
            .max_by_key(|r| (r.expires, r.pending()))
            .ok_or(Error::DENIED)?;
        Ok(json!({"status":request.status,"name":request.name}))
    }

    pub(super) fn verify(&mut self, ctx: &Context, actor: &str) -> Result<Value> {
        let id = ctx.text("request");
        let r = self
            .requests
            .get_mut(id)
            .filter(|r| r.status == "pending" && r.name != actor && r.requester != ctx.session)
            .ok_or(Error::DENIED)?;
        if !crypto::valid(ctx.key, id, ctx.text("code"), &r.signature) {
            r.attempts += 1;
            if r.attempts >= 3 {
                r.finish("locked")
            }
            return Err(Error::DENIED);
        }
        r.signature.clear();
        r.status = "verified".into();
        r.reviewer = Some(actor.into());
        Ok(json!({"verified":true}))
    }

    pub(super) fn decide(&mut self, ctx: &Context, actor: &str) -> Result<Value> {
        let r = self
            .requests
            .get_mut(ctx.text("request"))
            .filter(|r| r.pending() && r.name != actor && r.requester != ctx.session)
            .ok_or(Error::DENIED)?;
        match ctx.text("decision") {
            "approve"
                if r.status == "verified"
                    && r.reviewer.as_deref() == Some(actor)
                    && ctx.data["identity_confirmed"] == true
                    && !self.accounts.contains_key(&r.name) =>
            {
                self.accounts.insert(
                    r.name.clone(),
                    Account::new("admin", std::mem::take(&mut r.hash)),
                );
                r.finish("approved");
            }
            "decline"
                if r.reviewer
                    .as_deref()
                    .is_none_or(|reviewer| reviewer == actor) =>
            {
                r.finish("declined")
            }
            _ => return Err(Error::DENIED),
        }
        Ok(json!({"status":r.status}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn expires_at_the_deadline_and_releases_the_reserved_name() {
        let mut profile = Profile::default();
        profile.requests.insert(
            "test".into(),
            Request {
                name: "applicant".into(),
                requester: "viewer".into(),
                hash: "pending".into(),
                signature: vec![1],
                status: "verified".into(),
                expires: 900,
                attempts: 0,
                reviewer: Some("admin".into()),
            },
        );
        profile.expire(899);
        assert!(profile.ensure_available("applicant").is_err());
        profile.expire(900);
        assert!(profile.ensure_available("applicant").is_ok());
        let r = &profile.requests["test"];
        assert!(r.hash.is_empty() && r.signature.is_empty() && r.status == "expired");
    }
    #[test]
    fn leading_zeroes_are_part_of_a_scoped_single_use_code() {
        let key = [5; 32];
        let sig = crypto::sign(&key, "one", "001234");
        assert!(crypto::valid(&key, "one", "001234", &sig));
        assert!(!crypto::valid(&key, "two", "001234", &sig));
        assert!(!crypto::valid(&key, "one", "1234", &sig));
    }
}
