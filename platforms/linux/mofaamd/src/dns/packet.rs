//! The small part of the DNS wire format (RFC 1035) the filter needs: read
//! the question, build blocked, NXDOMAIN and SafeSearch answers, and read
//! the addresses in an upstream answer. Everything else is forwarded byte
//! for byte.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

const HEADER: usize = 12;
pub const TYPE_A: u16 = 1;
pub const TYPE_CNAME: u16 = 5;
pub const TYPE_AAAA: u16 = 28;
const RCODE_NOERROR: u8 = 0;
const RCODE_FORMERR: u8 = 1;
const RCODE_SERVFAIL: u8 = 2;
const RCODE_NXDOMAIN: u8 = 3;
/// Short, so a blocked site works again soon after the session ends.
const BLOCK_TTL: u32 = 10;

#[derive(Debug, PartialEq, Eq)]
pub struct Question {
    /// Lowercase name without the trailing dot, e.g. `www.example.org`.
    pub name: String,
    pub qtype: u16,
    /// Byte offset just after the question section.
    end: usize,
}

/// Reads the single question of a standard query. Returns `None` for
/// anything else (responses, several questions, compressed names, junk).
pub fn parse_query(msg: &[u8]) -> Option<Question> {
    if msg.len() < HEADER {
        return None;
    }
    let is_response = msg[2] & 0x80 != 0;
    let opcode = (msg[2] >> 3) & 0x0f;
    let qdcount = u16::from_be_bytes([msg[4], msg[5]]);
    if is_response || opcode != 0 || qdcount != 1 {
        return None;
    }
    let mut pos = HEADER;
    let mut labels: Vec<String> = Vec::new();
    loop {
        let len = *msg.get(pos)? as usize;
        pos += 1;
        if len == 0 {
            break;
        }
        // 0xC0 = compression pointer, not allowed in a query's question.
        if len > 63 {
            return None;
        }
        let label = msg.get(pos..pos + len)?;
        labels.push(String::from_utf8_lossy(label).to_ascii_lowercase());
        pos += len;
        if pos - HEADER > 255 {
            return None;
        }
    }
    let qtype = u16::from_be_bytes([*msg.get(pos)?, *msg.get(pos + 1)?]);
    msg.get(pos + 2..pos + 4)?; // qclass
    Some(Question {
        name: labels.join("."),
        qtype,
        end: pos + 4,
    })
}

/// Answer for a blocked name: `0.0.0.0` for A, `::` for AAAA (connections
/// fail at once instead of timing out), NXDOMAIN for other types.
pub fn blocked_answer(query: &[u8], q: &Question) -> Vec<u8> {
    let rdata: &[u8] = match q.qtype {
        TYPE_A => &[0; 4],
        TYPE_AAAA => &[0; 16],
        _ => return reply(query, q, RCODE_NXDOMAIN),
    };
    let mut out = reply(query, q, RCODE_NOERROR);
    out[7] = 1; // ancount
    out.extend_from_slice(&[0xC0, 0x0C]); // name: pointer to the question
    out.extend_from_slice(&q.qtype.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes()); // class IN
    out.extend_from_slice(&BLOCK_TTL.to_be_bytes());
    out.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
    out.extend_from_slice(rdata);
    out
}

pub fn nxdomain(query: &[u8], q: &Question) -> Vec<u8> {
    reply(query, q, RCODE_NXDOMAIN)
}

pub fn servfail(query: &[u8], q: &Question) -> Vec<u8> {
    reply(query, q, RCODE_SERVFAIL)
}

/// FORMERR for a message that can't be parsed but has a header.
pub fn formerr(query: &[u8]) -> Option<Vec<u8>> {
    if query.len() < HEADER || query[2] & 0x80 != 0 {
        return None;
    }
    let mut out = query[..HEADER].to_vec();
    out[2] = 0x80 | (query[2] & 0x79); // QR, keep opcode and RD
    out[3] = 0x80 | RCODE_FORMERR;
    out[4..HEADER].fill(0);
    Some(out)
}

/// Header + the original question, with no answer records.
fn reply(query: &[u8], q: &Question, rcode: u8) -> Vec<u8> {
    let mut out = Vec::with_capacity(q.end + 32);
    out.extend_from_slice(&query[..2]); // id
    out.push(0x80 | (query[2] & 0x79)); // QR, opcode, RD; AA and TC cleared
    out.push(0x80 | rcode); // RA
    out.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 0]); // qd=1 an=0 ns=0 ar=0
    out.extend_from_slice(&query[HEADER..q.end]);
    out
}

/// No answer records, no error ("this name has no record of that type").
pub fn nodata(query: &[u8], q: &Question) -> Vec<u8> {
    reply(query, q, RCODE_NOERROR)
}

/// A SafeSearch answer: `name CNAME target`, then the target's addresses
/// (`records`, each `(ttl, rdata)` of the question's type).
pub fn cname_answer(
    query: &[u8],
    q: &Question,
    target: &str,
    records: &[(u32, Vec<u8>)],
) -> Vec<u8> {
    let mut out = reply(query, q, RCODE_NOERROR);
    let an = 1 + records.len().min(64) as u16;
    out[6..8].copy_from_slice(&an.to_be_bytes());
    let cname_rdata = encode_name(target);
    let target_at = out.len() + 12; // where the CNAME's rdata starts
    out.extend_from_slice(&[0xC0, 0x0C]);
    out.extend_from_slice(&TYPE_CNAME.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&SAFE_TTL.to_be_bytes());
    out.extend_from_slice(&(cname_rdata.len() as u16).to_be_bytes());
    out.extend_from_slice(&cname_rdata);
    for (ttl, rdata) in records.iter().take(64) {
        // Owner name: a pointer to the target name written above.
        out.extend_from_slice(&(0xC000u16 | target_at as u16).to_be_bytes());
        out.extend_from_slice(&q.qtype.to_be_bytes());
        out.extend_from_slice(&1u16.to_be_bytes());
        out.extend_from_slice(&(*ttl).min(SAFE_TTL).to_be_bytes());
        out.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
        out.extend_from_slice(rdata);
    }
    out
}

/// TTL of SafeSearch answers: short, so normal search returns soon after
/// the adult category is turned off.
const SAFE_TTL: u32 = 60;

fn encode_name(name: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(name.len() + 2);
    for label in name.split('.').filter(|l| !l.is_empty()) {
        out.push(label.len().min(63) as u8);
        out.extend_from_slice(&label.as_bytes()[..label.len().min(63)]);
    }
    out.push(0);
    out
}

/// A standard recursive query for `name`, with a random id.
pub fn build_query(name: &str, qtype: u16) -> Vec<u8> {
    let id: u16 = rand::random();
    let mut m = id.to_be_bytes().to_vec();
    m.extend_from_slice(&[0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0]);
    m.extend_from_slice(&encode_name(name));
    m.extend_from_slice(&qtype.to_be_bytes());
    m.extend_from_slice(&1u16.to_be_bytes());
    m
}

/// One record of a response's answer section.
#[derive(Debug, PartialEq, Eq)]
pub struct Record {
    pub rtype: u16,
    pub ttl: u32,
    pub rdata: Vec<u8>,
}

/// The answer records of a response. Empty for anything that isn't a
/// well-formed response.
pub fn answer_records(msg: &[u8]) -> Vec<Record> {
    let mut out = Vec::new();
    if msg.len() < HEADER || msg[2] & 0x80 == 0 {
        return out;
    }
    let qd = u16::from_be_bytes([msg[4], msg[5]]);
    let an = u16::from_be_bytes([msg[6], msg[7]]);
    let mut pos = HEADER;
    for _ in 0..qd {
        let Some(p) = skip_name(msg, pos) else {
            return out;
        };
        pos = p + 4;
    }
    for _ in 0..an {
        let Some(p) = skip_name(msg, pos) else {
            return out;
        };
        let Some(fixed) = msg.get(p..p + 10) else {
            return out;
        };
        let rtype = u16::from_be_bytes([fixed[0], fixed[1]]);
        let ttl = u32::from_be_bytes([fixed[4], fixed[5], fixed[6], fixed[7]]);
        let len = u16::from_be_bytes([fixed[8], fixed[9]]) as usize;
        let Some(rdata) = msg.get(p + 10..p + 10 + len) else {
            return out;
        };
        out.push(Record {
            rtype,
            ttl,
            rdata: rdata.to_vec(),
        });
        pos = p + 10 + len;
    }
    out
}

/// The A and AAAA addresses in a response.
pub fn answer_ips(msg: &[u8]) -> Vec<IpAddr> {
    answer_records(msg)
        .into_iter()
        .filter_map(|r| match (r.rtype, r.rdata.len()) {
            (TYPE_A, 4) => {
                let b: [u8; 4] = r.rdata.try_into().ok()?;
                Some(IpAddr::V4(Ipv4Addr::from(b)))
            }
            (TYPE_AAAA, 16) => {
                let b: [u8; 16] = r.rdata.try_into().ok()?;
                Some(IpAddr::V6(Ipv6Addr::from(b)))
            }
            _ => None,
        })
        .collect()
}

/// The position just after a (possibly compressed) name.
fn skip_name(msg: &[u8], mut pos: usize) -> Option<usize> {
    for _ in 0..128 {
        let len = *msg.get(pos)?;
        match len {
            0 => return Some(pos + 1),
            l if l & 0xC0 == 0xC0 => {
                msg.get(pos + 1)?;
                return Some(pos + 2);
            }
            l if l > 63 => return None,
            l => pos += 1 + l as usize,
        }
    }
    None
}

/// The id of a DNS message, used to match an upstream answer to its query.
pub fn id(msg: &[u8]) -> Option<[u8; 2]> {
    Some([*msg.first()?, *msg.get(1)?])
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Builds a standard query with EDNS-free header and RD set.
    pub fn query(name: &str, qtype: u16) -> Vec<u8> {
        let mut m = vec![0x12, 0x34, 0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0];
        for label in name.split('.').filter(|l| !l.is_empty()) {
            m.push(label.len() as u8);
            m.extend_from_slice(label.as_bytes());
        }
        m.push(0);
        m.extend_from_slice(&qtype.to_be_bytes());
        m.extend_from_slice(&1u16.to_be_bytes());
        m
    }

    fn rcode(m: &[u8]) -> u8 {
        m[3] & 0x0f
    }

    /// A response to `query` with the given A/AAAA addresses, the way
    /// real servers write it (owner names compressed).
    pub fn response(query: &[u8], ips: &[IpAddr]) -> Vec<u8> {
        let q = parse_query(query).unwrap();
        let mut r = reply(query, &q, RCODE_NOERROR);
        r[6..8].copy_from_slice(&(ips.len() as u16).to_be_bytes());
        for ip in ips {
            r.extend_from_slice(&[0xC0, 0x0C]);
            let (t, data) = match ip {
                IpAddr::V4(v) => (TYPE_A, v.octets().to_vec()),
                IpAddr::V6(v) => (TYPE_AAAA, v.octets().to_vec()),
            };
            r.extend_from_slice(&t.to_be_bytes());
            r.extend_from_slice(&[0, 1, 0, 0, 0, 60]);
            r.extend_from_slice(&(data.len() as u16).to_be_bytes());
            r.extend_from_slice(&data);
        }
        r
    }

    #[test]
    fn reads_addresses_from_answers() {
        let qm = query("example.org", TYPE_A);
        let ips: Vec<IpAddr> = vec!["203.0.114.1".parse().unwrap(), "2a00::1".parse().unwrap()];
        assert_eq!(answer_ips(&response(&qm, &ips)), ips);
        // Queries and junk give nothing, and never panic.
        assert!(answer_ips(&qm).is_empty());
        let full = response(&qm, &ips);
        for cut in 0..full.len() {
            let _ = answer_ips(&full[..cut]);
        }
    }

    #[test]
    fn safe_search_answer_is_cname_plus_addresses() {
        let qm = query("www.google.com", TYPE_A);
        let q = parse_query(&qm).unwrap();
        let a = cname_answer(
            &qm,
            &q,
            "forcesafesearch.google.com",
            &[(300, vec![216, 239, 38, 120])],
        );
        assert_eq!(rcode(&a), 0);
        let recs = answer_records(&a);
        assert_eq!(recs.len(), 2);
        assert_eq!(recs[0].rtype, TYPE_CNAME);
        assert_eq!(recs[0].rdata, encode_name("forcesafesearch.google.com"));
        assert_eq!(recs[1].rtype, TYPE_A);
        assert_eq!(recs[1].ttl, 60);
        assert_eq!(
            answer_ips(&a),
            vec!["216.239.38.120".parse::<IpAddr>().unwrap()]
        );
        // The pointer in the second record leads to the target name.
        let p = a.len() - 4 - 10 - 2;
        let ptr = (u16::from_be_bytes([a[p], a[p + 1]]) & 0x3fff) as usize;
        assert_eq!(
            &a[ptr..ptr + 16],
            &encode_name("forcesafesearch.google.com")[..16]
        );
    }

    #[test]
    fn built_query_parses() {
        let q = parse_query(&build_query("restrict.youtube.com", TYPE_AAAA)).unwrap();
        assert_eq!(q.name, "restrict.youtube.com");
        assert_eq!(q.qtype, TYPE_AAAA);
    }

    #[test]
    fn parses_question() {
        let q = parse_query(&query("WWW.Example.org", TYPE_A)).unwrap();
        assert_eq!(q.name, "www.example.org");
        assert_eq!(q.qtype, TYPE_A);
    }

    #[test]
    fn rejects_bad_messages() {
        assert!(parse_query(&[]).is_none());
        assert!(parse_query(&[0; 11]).is_none());
        let mut resp = query("a.com", TYPE_A);
        resp[2] |= 0x80;
        assert!(parse_query(&resp).is_none());
        let full = query("example.org", TYPE_A);
        for cut in 12..full.len() {
            assert!(parse_query(&full[..cut]).is_none(), "cut at {cut}");
        }
        let mut ptr = full[..12].to_vec();
        ptr.extend_from_slice(&[0xC0, 0x0C, 0, 1, 0, 1]);
        assert!(parse_query(&ptr).is_none());
    }

    #[test]
    fn never_panics_on_random_input() {
        let mut x: u32 = 1;
        for _ in 0..20_000 {
            let len = (x % 80) as usize;
            let msg: Vec<u8> = (0..len)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 17;
                    x ^= x << 5;
                    x as u8
                })
                .collect();
            if let Some(q) = parse_query(&msg) {
                let _ = blocked_answer(&msg, &q);
            }
            let _ = formerr(&msg);
        }
    }

    #[test]
    fn blocked_a_is_zero_address() {
        let qm = query("example.org", TYPE_A);
        let q = parse_query(&qm).unwrap();
        let a = blocked_answer(&qm, &q);
        assert_eq!(&a[..2], &[0x12, 0x34]);
        assert_eq!(a[2] & 0x80, 0x80);
        assert_eq!(rcode(&a), 0);
        assert_eq!(u16::from_be_bytes([a[6], a[7]]), 1);
        assert!(a.ends_with(&[0, 4, 0, 0, 0, 0]));
    }

    #[test]
    fn blocked_aaaa_and_other_types() {
        let qm = query("example.org", TYPE_AAAA);
        let a = blocked_answer(&qm, &parse_query(&qm).unwrap());
        assert!(a.ends_with(&[0u8; 16]));
        let qm = query("example.org", 16);
        let a = blocked_answer(&qm, &parse_query(&qm).unwrap());
        assert_eq!(rcode(&a), 3);
    }

    #[test]
    fn nxdomain_and_formerr() {
        let qm = query("use-application-dns.net", TYPE_A);
        let a = nxdomain(&qm, &parse_query(&qm).unwrap());
        assert_eq!(rcode(&a), 3);
        assert_eq!(u16::from_be_bytes([a[6], a[7]]), 0);
        let f = formerr(&qm[..12]).unwrap();
        assert_eq!(rcode(&f), 1);
    }
}
