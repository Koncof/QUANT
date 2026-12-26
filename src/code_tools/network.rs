use super::{Action::*, *};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

fn parse(s: &str) -> Option<(u128, u32)> {
    Some(match s.trim().parse().ok()? {
        IpAddr::V4(x) => (u32::from(x) as u128, 32),
        IpAddr::V6(x) => (u128::from(x), 128),
    })
}
fn ip(x: u128, bits: u32) -> String {
    if bits == 32 {
        Ipv4Addr::from(x as u32).to_string()
    } else {
        Ipv6Addr::from(x).to_string()
    }
}
fn mask(k: u32) -> u128 {
    1u128.checked_shl(k).map_or(u128::MAX, |x| x - 1)
}

pub fn solve(a: Action, s: &str, en: bool, _: &AtomicBool) -> Option<String> {
    match a {
        Subnet => {
            let (addr, p) = s.split_once('/')?;
            let (x, b) = parse(addr)?;
            let n = p.parse::<u32>().ok().or_else(|| {
                let (m, k) = parse(p)?;
                let n = m.count_ones();
                (b == k && m == (mask(b) ^ mask(b - n))).then_some(n)
            })?;
            let host = mask(b.checked_sub(n)?);
            Some(format!(
                "{}/{}\n{} – {}\n{} {}",
                ip(x & !host, b),
                n,
                ip(x & !host, b),
                ip(x | host, b),
                tr(en, "Maska", "Mask"),
                ip(mask(b) ^ host, b)
            ))
        }
        Range => {
            let (x, y) = s.split_once(';')?;
            let (mut l, b) = parse(x)?;
            let (h, k) = parse(y)?;
            if b != k || l > h {
                return None;
            }
            let mut rows = vec![];
            loop {
                let mut n = l.trailing_zeros().min(b);
                while mask(n) > h - l {
                    n -= 1;
                }
                rows.push(format!("{}/{}", ip(l, b), b - n));
                let end = l | mask(n);
                if end == h {
                    break;
                }
                l = end + 1;
            }
            Some(rows.join("\n"))
        }
        Ip => {
            if let Some((n, b)) = parse(s) {
                return Some(format!("{n}\n{n:X}\n{n:0width$b}", width = b as usize));
            }
            if let Some(x) = s.strip_prefix("6;") {
                return Some(ip(x.trim().parse().ok()?, 128));
            }
            Some(ip(s.parse::<u32>().ok()? as u128, 32))
        }
        Ports => Some(
            [
                "20 FTP data",
                "21 FTP",
                "22 SSH",
                "23 Telnet",
                "25 SMTP",
                "53 DNS",
                "67 DHCP",
                "80 HTTP",
                "110 POP3",
                "123 NTP",
                "143 IMAP",
                "389 LDAP",
                "443 HTTPS",
                "445 SMB",
                "465 SMTPS",
                "587 SMTP submission",
                "636 LDAPS",
                "853 DNS over TLS",
                "993 IMAPS",
                "995 POP3S",
                "1883 MQTT",
                "3306 MySQL",
                "3389 RDP",
                "5432 PostgreSQL",
                "6379 Redis",
                "8080 HTTP",
            ]
            .into_iter()
            .filter(|x| {
                x.split_whitespace().next() == Some(s)
                    || x.to_lowercase().contains(&s.to_lowercase()) && !s.starts_with(|c: char| c.is_ascii_digit())
            })
            .collect::<Vec<_>>()
            .join("\n"),
        ),
        _ => None,
    }
}
