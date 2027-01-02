use super::*;

impl LiveVm {
    // A busy response can race the last heartbeat. Retry admission only, never
    // replay an accepted job or a validation failure from its result.
    pub(super) async fn discover(
        self,
        id: &str,
        epoch: u64,
        data: &mut Value,
    ) -> backend::Response {
        data["background"] = true.into();
        let mut accepted = backend::call(id, "world", data).await;
        if matches!(accepted, Err(409)) {
            while self.current(epoch) {
                let sampled = client_ms();
                let snapshot = backend::call(id, "snapshot", &json!({})).await?;
                if !self.current(epoch)
                    || !self.accept(id, snapshot, sampled)
                    || !self.current(epoch)
                {
                    return Err(403);
                }
                if self.status.with_untracked(|s| s["pending"].is_null()) {
                    data["revision"] = self.status.with_untracked(|s| s["revision"].clone());
                    accepted = backend::call(id, "world", data).await;
                    break;
                }
                TimeoutFuture::new(1500).await;
            }
        }
        let reply = accepted?;
        let Some(job) = reply["job"].as_str() else {
            return Ok(reply);
        };
        let query =
            json!({"operation":"discovery_result","session_id":data["session_id"],"job":job});
        let mut failures = 0;
        let mut delay = 200;
        loop {
            TimeoutFuture::new(delay).await;
            if !self.current(epoch) {
                return Err(403);
            }
            delay = 1500;
            match backend::call(id, "world", &query).await {
                Ok(value) if value["progress"].is_object() => failures = 0,
                Err(0 | 502..=504) if failures < 3 => failures += 1,
                result => return result,
            }
        }
    }
}
