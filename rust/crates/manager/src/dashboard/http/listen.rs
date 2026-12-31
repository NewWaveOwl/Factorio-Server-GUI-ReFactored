use super::*;
use crate::dashboard::network::Listeners;
use tokio::net::TcpListener;

fn destination(value: &OsString) -> Result<SocketAddr> {
    let addr: SocketAddr = value
        .to_str()
        .and_then(|s| s.parse().ok())
        .ok_or(Error::invalid(HELP))?;
    let IpAddr::V4(ip) = addr.ip() else {
        return Err(Error::invalid(HELP));
    };
    if ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || ip.is_broadcast()
        || addr.port() == 0
    {
        return Err(Error::invalid(
            "Specify an individual VPN IPv4 address and port",
        ));
    }
    Ok(addr)
}

pub(in crate::dashboard) async fn serve(
    store: Store,
    dir: &Path,
    port: u16,
    options: &[OsString],
    host: Option<Arc<crate::dashboard::host::Host>>,
) -> Result<Value> {
    let (feed, options) = match options {
        [flag, dir, rest @ ..] if flag == "--feed" => {
            (Some(crate::tree::source(Path::new(dir))?), rest)
        }
        _ => (None, options),
    };
    let (reports, options) =
        crate::dashboard::reports::Reports::start(&store, dir, options).await?;
    let (viewer, trusted, options) = match options {
        [rest @ .., flag, addr] if flag == "--viewer-http" || flag == "--trusted-vpn-http" => {
            (Some(destination(addr)?), flag == "--trusted-vpn-http", rest)
        }
        _ => (None, false, options),
    };
    let tls = match options {
        [] => None,
        [flag, addr, cert, key] if flag == "--https" => {
            let addr = destination(addr)?;
            if viewer.is_some_and(|v| v.ip() != addr.ip() || v.port() == addr.port()) {
                return Err(Error::invalid(
                    "Use the same VPN address with separate viewer and HTTPS ports",
                ));
            }
            let config = axum_server::tls_rustls::RustlsConfig::from_pem_file(cert, key).await?;
            let listener = TcpListener::bind(addr).await?.into_std()?;
            Some((addr, axum_server::from_tcp_rustls(listener, config)?))
        }
        _ => return Err(Error::invalid(HELP)),
    };
    // Bind every requested port before allowing the game to autostart.
    let http = match viewer {
        Some(addr) => Some((addr, TcpListener::bind(addr).await?)),
        None => None,
    };
    let local = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port))).await?;
    let address = local.local_addr()?;
    if let Some(game) = &host {
        game.begin();
    }
    let shared = Arc::new(Shared {
        host,
        store: Mutex::new(store),
        feed,
        reports,
        feeds: Mutex::default(),
        rates: Mutex::default(),
        changed: watch::channel(0).0,
        listeners: Listeners {
            https: tls.as_ref().map(|(a, _)| *a),
            viewer,
            trusted,
        },
    });
    let service = |address| {
        Site {
            address,
            shared: shared.clone(),
            http_admin: false,
        }
        .router()
        .into_make_service_with_connect_info::<SocketAddr>()
    };
    println!("http://{address}");
    tokio::select! {
        r=axum::serve(local,service(address))=>r?,
        r=async {
            match tls {
                Some((addr, listener))=>listener.serve(service(addr)).await,
                None=>std::future::pending().await,
            }
        }=>r?,
        r=async {
            match http {
                Some((addr, listener))=>axum::serve(listener,service(addr)).await,
                None=>std::future::pending().await,
            }
        }=>r?,
    }
    Ok(Value::Null)
}
