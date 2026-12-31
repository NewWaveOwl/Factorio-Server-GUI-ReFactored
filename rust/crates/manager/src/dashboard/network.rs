use super::{Error, Result, access::Context, crypto};
use ipnet::IpNet;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::net::{IpAddr, SocketAddr};

#[derive(Clone, Copy)]
pub struct Listeners {
    pub https: Option<SocketAddr>,
    pub viewer: Option<SocketAddr>,
    pub trusted: bool,
}

impl Listeners {
    pub fn admin_link(self, id: &str) -> Option<String> {
        self.https
            .map(|addr| format!("https://{addr}/play#server/{id}"))
    }

    pub fn viewer_link(self, id: &str) -> Option<String> {
        self.viewer
            .map(|addr| format!("http://{addr}/play#server/{id}"))
    }

    pub fn trusted_link(self, id: &str) -> Option<String> {
        self.viewer
            .filter(|_| self.trusted)
            .map(|addr| format!("http://{addr}/admin#server/{id}"))
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Peer {
    pub source: IpAddr,
    pub destination: IpAddr,
    pub http_admin: bool,
}
impl Peer {
    // Cookies are scoped by host and path, not port. Keep even manually
    // forwarded tokens separate from HTTPS sessions, including on logout.
    pub fn session_key(&self, token: &str) -> String {
        let digest = crypto::digest(token);
        if self.http_admin {
            format!("vpn-http:{digest}")
        } else {
            digest
        }
    }

    pub fn local(&self) -> bool {
        self.source.is_loopback() && self.destination.is_loopback()
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Policy {
    pub mode: String,
    pub adapter: String,
    pub range: String,
    pub viewer: Option<String>,
    pub two_factor: bool,
}
impl Default for Policy {
    fn default() -> Self {
        Self {
            mode: "private".into(),
            adapter: String::new(),
            range: String::new(),
            viewer: None,
            two_factor: false,
        }
    }
}

pub fn interfaces() -> Value {
    let Ok(items) = if_addrs::get_if_addrs() else {
        return Value::Null;
    };
    Value::Array(
        items
            .iter()
            .filter(|i| !i.is_loopback())
            .map(|i| {
                json!({
                    "name":i.name,"address":i.ip(),"up":i.is_oper_up(),"reachable":"unknown"
                })
            })
            .collect(),
    )
}

fn adapter_up(name: &str, destination: IpAddr) -> bool {
    if_addrs::get_if_addrs().is_ok_and(|items| {
        let mut matching = items
            .iter()
            .filter(|i| i.ip() == destination && !i.is_loopback());
        matching
            .next()
            .is_some_and(|i| i.name == name && i.is_oper_up())
            && matching.next().is_none()
    })
}

impl Policy {
    pub fn shares_viewer(&self) -> bool {
        matches!(self.mode.as_str(), "vpn-viewer" | "trusted-vpn")
    }

    pub fn allows(&self, peer: &Peer) -> bool {
        peer.local() || (self.admits(peer) && adapter_up(&self.adapter, peer.destination))
    }
    fn admits(&self, peer: &Peer) -> bool {
        (self.shares_viewer() || matches!(self.mode.as_str(), "everyone" | "admins"))
            && (!peer.http_admin || self.mode == "trusted-vpn")
            && !peer.source.is_loopback()
            && !peer.destination.is_loopback()
            && self
                .range
                .parse::<IpNet>()
                .is_ok_and(|net| net.prefix_len() > 0 && net.contains(&peer.source))
    }

    pub fn update(&self, ctx: &Context) -> Result<Self> {
        let mut next = self.clone();
        if let Some(flag) = ctx.data.get("two_factor") {
            next.two_factor = flag.as_bool().ok_or(Error::DENIED)?;
        }
        if ctx.text("new_password") != ctx.text("confirm")
            || (ctx.data["clear_viewer"] == true && !ctx.text("new_password").is_empty())
        {
            return Err(Error::invalid("Check viewer password and confirmation"));
        }
        if ctx.data["clear_viewer"] == true {
            next.viewer = None
        }
        if !ctx.text("new_password").is_empty() {
            next.viewer = Some(crypto::password(ctx.text("new_password"))?);
        }
        if let Some(mode) = ctx.data.get("mode") {
            match mode.as_str() {
                Some("private") => {
                    next.mode = "private".into();
                    next.range.clear();
                    next.adapter.clear();
                }
                Some("everyone" | "admins" | "vpn-viewer" | "trusted-vpn") => {
                    if mode == "trusted-vpn"
                        && (!ctx.listeners.trusted || ctx.data["confirm_http_admin"] != true)
                    {
                        return Err(Error::invalid(
                            "Trusted VPN requires explicit HTTP admin confirmation",
                        ));
                    }
                    let listener = if mode == "vpn-viewer" || mode == "trusted-vpn" {
                        ctx.listeners.viewer
                    } else {
                        ctx.listeners.https
                    }
                    .ok_or(Error::invalid("Configure the selected VPN listener first"))?
                    .ip();
                    let range = ctx
                        .text("range")
                        .parse::<IpNet>()
                        .map_err(|_| Error::invalid("Invalid peer range"))?;
                    let adapter = ctx.text("adapter");
                    if range.prefix_len() == 0
                        || range != range.trunc()
                        || !adapter_up(adapter, listener)
                        || listener.is_ipv4() != range.addr().is_ipv4()
                        || ctx.data["confirm_sharing"] != true
                    {
                        return Err(Error::invalid(
                            "Confirm the range and choose the active VPN interface",
                        ));
                    }
                    next.mode = ctx.text("mode").into();
                    next.range = range.trunc().to_string();
                    next.adapter = adapter.into();
                }
                _ => return Err(Error::DENIED),
            }
        }
        if next.shares_viewer() && next.viewer.is_some() {
            return Err(Error::invalid("Password-protected viewing requires HTTPS"));
        }
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_wrong_network_and_wrong_destination_fail_closed() {
        let mut peer = Peer {
            http_admin: false,
            source: "10.0.0.8".parse().unwrap(),
            destination: "10.0.0.1".parse().unwrap(),
        };
        let mut policy = Policy::default();
        assert!(!policy.allows(&peer));
        policy.mode = "everyone".into();
        policy.range = "10.0.0.0/24".into();
        assert!(policy.admits(&peer));
        assert!(!policy.allows(&peer));
        peer.source = "10.0.1.8".parse().unwrap();
        assert!(!policy.admits(&peer));
    }
}
