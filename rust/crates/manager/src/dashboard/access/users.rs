use super::*;

impl Profile {
    pub(super) fn admin(&self, ctx: &Context) -> Value {
        let users: Vec<_> = self
            .accounts
            .iter()
            .map(|(name, a)| {
                json!({
                    "name":name,"role":a.role,"banned":a.banned,"temporary":a.temporary
                })
            })
            .collect();
        let mut data =
            json!({"users":users,"requests":self.queue(),"two_factor":self.policy.two_factor});
        if ctx.peer.local() {
            data["policy"] = json!({"mode":self.policy.mode,"adapter":self.policy.adapter,
             "range":self.policy.range,"viewer_password":self.policy.viewer.is_some(),
             "active_sessions":self.sessions.len(), "clients":self.sessions.values().map(|s|s.peer.source).collect::<std::collections::BTreeSet<_>>()});
            data["interfaces"] = super::super::network::interfaces();
            data["tls"] = json!(ctx.listeners.https.map(|addr| addr.ip()));
            data["vpn_ip"] = json!(ctx.listeners.https.or(ctx.listeners.viewer).map(|a| a.ip()));
            data["viewer_link"] = json!(ctx.listeners.viewer_link(ctx.id));
            data["trusted_link"] = json!(ctx.listeners.trusted_link(ctx.id));
            data["admin_link"] = json!(ctx.listeners.admin_link(ctx.id));
        }
        data
    }

    pub(super) fn revoke(&mut self, name: &str) {
        self.sessions.retain(|_, s| s.name.as_deref() != Some(name));
        self.enrollments.retain(|_, e| e.name != name);
        self.cancel_reviews(name);
    }

    pub(super) fn member(&mut self, ctx: &Context, actor: &str, role: &str) -> Result<Value> {
        let name = username(ctx.text("username"))?;
        let operation = ctx.text("operation");
        let target = ctx.text("role");
        if actor == name {
            return Err(Error::invalid("Use a different administrator"));
        }
        if role != "owner"
            && (target == "owner" || self.accounts.get(&name).is_some_and(|a| a.role == "owner"))
        {
            return Err(Error::DENIED);
        }
        if matches!(operation, "create" | "role") && !matches!(target, "owner" | "admin" | "viewer")
        {
            return Err(Error::invalid("Invalid role"));
        }
        if operation == "create" {
            self.ensure_available(&name)?;
            let mut account = Account::new(target, ctx.new_password()?);
            account.temporary = true;
            self.accounts.insert(name, account);
        } else {
            let account = self.accounts.get(&name).ok_or(Error::DENIED)?;
            let protected = account.role == "owner"
                || (account.role == "admin"
                    && !self
                        .accounts
                        .values()
                        .any(|a| a.role == "owner" && !a.banned));
            if protected
                && !account.banned
                && matches!(operation, "ban" | "remove" | "role" | "reset")
                && !self
                    .accounts
                    .iter()
                    .any(|(n, a)| *n != name && !a.banned && !a.temporary && a.role == account.role)
            {
                return Err(Error::invalid("Keep an active owner or administrator"));
            }
            let account = self.accounts.get_mut(&name).unwrap();
            match operation {
                "role" => account.role = target.to_owned(),
                "ban" => account.banned = true,
                "reinstate" => account.banned = false,
                "reset" => {
                    account.hash = ctx.new_password()?;
                    account.temporary = true;
                }
                "remove" => {
                    self.accounts.remove(&name);
                }
                _ => return Err(Error::invalid("Unknown operation")),
            }
            self.revoke(&name);
        }
        Ok(json!({"changed":true}))
    }
}
