//! Finding the server on the LAN with multicast DNS: the server advertises
//! `_goldman._tcp.local.`, and `goldman connect` without a URL browses for it.
//! Discovery only suggests a URL; trust still comes from the certificate the user
//! confirms.

use std::collections::BTreeSet;
use std::net::IpAddr;
use std::time::{Duration, Instant};

use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};

use crate::error::{Error, Result};

/// The DNS-SD service type the server advertises.
pub const SERVICE_TYPE: &str = "_goldman._tcp.local.";

/// A server found on the LAN.
#[derive(Clone, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub struct Found {
    /// The instance name the server advertised (its host name).
    pub name: String,
    /// The URL to connect to, by address: an address works where `.local` names don't
    /// resolve (Windows without Bonjour, most Linux without nss-mdns).
    pub url: String,
    /// The server's app version, as advertised.
    pub version: Option<String>,
}

/// Advertises the server while it lives.
pub struct Advertisement {
    daemon: ServiceDaemon,
}

impl Advertisement {
    /// Starts answering mDNS queries for a server on `port`, named `instance`.
    pub fn start(instance: &str, port: u16) -> Result<Self> {
        let fail =
            |e: &dyn std::fmt::Display| Error::Server(format!("Cannot advertise on the LAN: {e}"));
        let daemon = ServiceDaemon::new().map_err(|e| fail(&e))?;
        let host = format!("{instance}.local.");
        let properties = [("version", env!("CARGO_PKG_VERSION"))];
        let info = ServiceInfo::new(SERVICE_TYPE, instance, &host, "", port, &properties[..])
            .map_err(|e| fail(&e))?
            .enable_addr_auto();
        daemon.register(info).map_err(|e| fail(&e))?;
        Ok(Self { daemon })
    }
}

impl Drop for Advertisement {
    fn drop(&mut self) {
        let _ = self.daemon.shutdown();
    }
}

/// The servers that answer within `wait`, sorted by name then URL.
pub fn browse(wait: Duration) -> Result<Vec<Found>> {
    let fail = |e: &dyn std::fmt::Display| Error::Client(format!("Cannot search the LAN: {e}"));
    let daemon = ServiceDaemon::new().map_err(|e| fail(&e))?;
    let events = daemon.browse(SERVICE_TYPE).map_err(|e| fail(&e))?;
    let deadline = Instant::now() + wait;
    let mut found = BTreeSet::new();
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        let Ok(event) = events.recv_timeout(left) else {
            break;
        };
        if let ServiceEvent::ServiceResolved(service) = event {
            let name = mdns_sd::instance_name_unescaped(&service.fullname)
                .trim_end_matches(SERVICE_TYPE)
                .trim_end_matches('.')
                .to_owned();
            let version = service.get_property_val_str("version").map(str::to_owned);
            let addresses: Vec<IpAddr> = service
                .get_addresses()
                .iter()
                .map(mdns_sd::ScopedIp::to_ip_addr)
                .collect();
            if let Some(address) = preferred(&addresses) {
                found.insert(Found {
                    name,
                    url: url_for(address, service.get_port()),
                    version,
                });
            }
        }
    }
    let _ = daemon.shutdown();
    Ok(found.into_iter().collect())
}

/// IPv4 before IPv6, and never a link-local IPv6 (it needs a zone to be dialled).
fn preferred(addresses: &[IpAddr]) -> Option<IpAddr> {
    let mut sorted: Vec<IpAddr> = addresses
        .iter()
        .copied()
        .filter(|a| match a {
            IpAddr::V4(_) => true,
            IpAddr::V6(v6) => (v6.segments()[0] & 0xffc0) != 0xfe80,
        })
        .collect();
    sorted.sort_by_key(|a| (a.is_ipv6(), *a));
    sorted.first().copied()
}

fn url_for(address: IpAddr, port: u16) -> String {
    match address {
        IpAddr::V4(v4) => format!("https://{v4}:{port}"),
        IpAddr::V6(v6) => format!("https://[{v6}]:{port}"),
    }
}
