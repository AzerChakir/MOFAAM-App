//! DNS over HTTPS (DoH) servers. A browser or app that uses DoH sends its
//! lookups past the DNS filter inside normal HTTPS. While any blocklist
//! applies, the filter refuses to look up these servers' names and
//! nftables rejects HTTPS (TCP and UDP 443) to their fixed addresses.
//!
//! No list like this can be complete (platform-limitations: "DoH inside
//! apps"). It covers the providers that browsers offer in their settings.

use std::net::IpAddr;

use super::matcher::domain_matches;

/// DoH server names. Each one also covers its subdomains.
pub const DOH_DOMAINS: &[&str] = &[
    "dns.google",
    "dns.google.com",
    "cloudflare-dns.com",
    "one.one.one.one",
    "dns.quad9.net",
    "dns9.quad9.net",
    "dns10.quad9.net",
    "dns11.quad9.net",
    "doh.opendns.com",
    "doh.familyshield.opendns.com",
    "dns.nextdns.io",
    "dns.adguard.com",
    "dns.adguard-dns.com",
    "family.adguard-dns.com",
    "unfiltered.adguard-dns.com",
    "doh.cleanbrowsing.org",
    "dns.mullvad.net",
    "doh.mullvad.net",
    "dns.controld.com",
    "freedns.controld.com",
    "doh.dns.sb",
    "dns0.eu",
    "doh.libredns.gr",
    "dns.alidns.com",
    "doh.pub",
    "dns.twnic.tw",
    "ordns.he.net",
    "doh.applied-privacy.net",
    "odvr.nic.cz",
];

/// Fixed addresses of public DoH resolvers. Plain DNS (port 53) to them
/// still works: it goes through the filter anyway.
pub const DOH_IPS: &[&str] = &[
    // Cloudflare
    "1.1.1.1",
    "1.0.0.1",
    "1.1.1.2",
    "1.0.0.2",
    "1.1.1.3",
    "1.0.0.3",
    "2606:4700:4700::1111",
    "2606:4700:4700::1001",
    "2606:4700:4700::1112",
    "2606:4700:4700::1002",
    "2606:4700:4700::1113",
    "2606:4700:4700::1003",
    // Google
    "8.8.8.8",
    "8.8.4.4",
    "2001:4860:4860::8888",
    "2001:4860:4860::8844",
    "2001:4860:4860::6464",
    "2001:4860:4860::64",
    // Quad9
    "9.9.9.9",
    "149.112.112.112",
    "9.9.9.10",
    "149.112.112.10",
    "9.9.9.11",
    "149.112.112.11",
    "2620:fe::fe",
    "2620:fe::9",
    "2620:fe::10",
    "2620:fe::fe:10",
    "2620:fe::11",
    "2620:fe::fe:11",
    // OpenDNS
    "208.67.222.222",
    "208.67.220.220",
    "208.67.222.123",
    "208.67.220.123",
    "2620:119:35::35",
    "2620:119:53::53",
    // AdGuard
    "94.140.14.14",
    "94.140.15.15",
    "94.140.14.15",
    "94.140.15.16",
    "94.140.14.140",
    "94.140.14.141",
    "2a10:50c0::ad1:ff",
    "2a10:50c0::ad2:ff",
    "2a10:50c0::bad1:ff",
    "2a10:50c0::bad2:ff",
    // CleanBrowsing
    "185.228.168.168",
    "185.228.169.168",
    "185.228.168.9",
    "185.228.169.9",
    "185.228.168.10",
    "185.228.169.11",
    // NextDNS
    "45.90.28.0",
    "45.90.30.0",
    // Mullvad
    "194.242.2.2",
    "194.242.2.3",
    "194.242.2.4",
    "194.242.2.5",
    "194.242.2.6",
    "194.242.2.9",
    // Control D
    "76.76.2.0",
    "76.76.10.0",
    "76.76.2.11",
    // DNS.SB, dns0.eu, AliDNS
    "185.222.222.222",
    "45.11.45.11",
    "193.110.81.0",
    "185.253.5.0",
    "223.5.5.5",
    "223.6.6.6",
];

pub fn is_doh_domain(host: &str) -> bool {
    DOH_DOMAINS.iter().any(|d| domain_matches(d, host))
}

/// The DoH addresses, split into IPv4 and IPv6 for the two nftables sets.
pub fn doh_ips() -> (Vec<IpAddr>, Vec<IpAddr>) {
    DOH_IPS
        .iter()
        .filter_map(|s| s.parse::<IpAddr>().ok())
        .partition(|ip| ip.is_ipv4())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_ip_parses() {
        let (v4, v6) = doh_ips();
        assert_eq!(v4.len() + v6.len(), DOH_IPS.len());
        assert!(v4.iter().any(|i| i.to_string() == "1.1.1.1"));
        assert!(v6.iter().all(|i| i.is_ipv6()));
    }

    #[test]
    fn matches_doh_names() {
        assert!(is_doh_domain("dns.google"));
        assert!(is_doh_domain("mozilla.cloudflare-dns.com"));
        assert!(is_doh_domain("abc123.dns.nextdns.io"));
        assert!(!is_doh_domain("google.com"));
        assert!(!is_doh_domain("cloudflare.com"));
    }
}
