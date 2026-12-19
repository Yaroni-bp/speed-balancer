use std::net::{IpAddr, SocketAddr};

use super::*;

fn sock(ip: &str, port: u16) -> SocketAddr {
    SocketAddr::new(ip.parse::<IpAddr>().unwrap(), port)
}

fn connect_v4(ip: [u8; 4], port: u16) -> Vec<u8> {
    let mut out = vec![5, 1, 0, 1];
    out.extend(ip);
    out.extend(port.to_be_bytes());
    out
}

#[test]
fn greeting_requires_user_pass_method() {
    assert_eq!(parse_greeting(&[5, 2, 0, 2]), Ok(Some(4)));
    assert_eq!(
        parse_greeting(&[5, 1, 0]),
        Err(SocksReply::NoAcceptableMethods)
    );
    assert_eq!(
        parse_greeting(&[5, 0]),
        Err(SocksReply::NoAcceptableMethods)
    );
    assert_eq!(SocksReply::NoAcceptableMethods.bytes(), vec![5, 0xFF]);
    assert_eq!(parse_greeting(&[4, 1, 0]), Err(SocksReply::Close));
    assert_eq!(parse_greeting(&[5, 3, 0]), Ok(None));
    assert_eq!(parse_greeting(&[]), Ok(None));
}

#[test]
fn auth_parses_credentials_and_hides_password() {
    let msg = [1, 2, b's', b'b', 3, b'p', b'w', b'd', 0xAA];
    let parsed = parse_auth(&msg).unwrap().unwrap();
    assert_eq!(parsed.len, 8);
    assert_eq!(parsed.value.username, b"sb");
    assert!(!format!("{:?}", parsed.value).contains("pwd"));
    assert_eq!(parse_auth(&msg[..6]), Ok(None));
    assert_eq!(parse_auth(&[1, 0, 1, b'x']), Err(SocksReply::AuthFailed));
    assert_eq!(parse_auth(&[5, 1, b'x']), Err(SocksReply::AuthFailed));
    assert_eq!(SocksReply::AuthFailed.bytes(), vec![1, 1]);
}

#[test]
fn only_connect_is_supported() {
    for cmd in [2u8, 3] {
        let mut req = connect_v4([8, 8, 8, 8], 443);
        req[1] = cmd;
        assert_eq!(parse_request(&req), Err(SocksReply::CommandNotSupported));
    }
    assert_eq!(SocksReply::CommandNotSupported.bytes()[1], 0x07);
    let mut bad_atyp = connect_v4([8, 8, 8, 8], 443);
    bad_atyp[3] = 9;
    assert_eq!(
        parse_request(&bad_atyp),
        Err(SocksReply::AddressTypeNotSupported)
    );
}

#[test]
fn request_parses_ipv4_ipv6_and_domain() {
    let req = connect_v4([8, 8, 8, 8], 443);
    let parsed = parse_request(&req).unwrap().unwrap();
    assert_eq!(parsed.value, Target::Addr(sock("8.8.8.8", 443)));
    assert_eq!(parsed.len, req.len());
    assert_eq!(parse_request(&req[..7]), Ok(None));
    let mut v6 = vec![5, 1, 0, 4];
    v6.extend(
        "2001:db8::1"
            .parse::<std::net::Ipv6Addr>()
            .unwrap()
            .octets(),
    );
    v6.extend(6881u16.to_be_bytes());
    let parsed = parse_request(&v6).unwrap().unwrap();
    assert_eq!(parsed.value, Target::Addr(sock("2001:db8::1", 6881)));
    let mut dom = vec![5, 1, 0, 3, 9];
    dom.extend(b"t.example");
    dom.extend(80u16.to_be_bytes());
    let expected = Target::Domain {
        host: "t.example".into(),
        port: 80,
    };
    assert_eq!(parse_request(&dom).unwrap().unwrap().value, expected);
    assert_eq!(parse_request(&dom[..8]), Ok(None));
}

#[test]
fn bad_domains_are_refused() {
    let with = |host: &[u8], port: u16| {
        let mut req = vec![5, 1, 0, 3, u8::try_from(host.len()).unwrap()];
        req.extend(host);
        req.extend(port.to_be_bytes());
        parse_request(&req)
    };
    assert_eq!(with(b"", 80), Err(SocksReply::GeneralFailure));
    assert_eq!(with(b"a b", 80), Err(SocksReply::GeneralFailure));
    assert_eq!(with(&[0xC3, 0x28], 80), Err(SocksReply::GeneralFailure));
    assert_eq!(with(b"t.example", 0), Err(SocksReply::NotAllowed));
}

#[test]
fn blocked_destinations_are_not_allowed() {
    let blocked = [
        "127.0.0.1",
        "127.255.0.9",
        "0.0.0.0",
        "0.1.2.3",
        "169.254.169.254",
        "224.0.0.1",
        "239.255.255.250",
        "::1",
        "::",
        "fe80::1",
        "febf::1",
        "ff02::1",
        "::ffff:127.0.0.1",
        "::127.0.0.1",
        "::ffff:169.254.1.1",
        "::ffff:0.0.0.0",
        "::ffff:224.0.0.1",
    ];
    for ip in blocked {
        assert_eq!(
            check_destination(sock(ip, 443)),
            Err(SocksReply::NotAllowed),
            "{ip}"
        );
    }
    assert_eq!(
        check_destination(sock("8.8.8.8", 0)),
        Err(SocksReply::NotAllowed)
    );
    let raw = connect_v4([127, 0, 0, 1], 80);
    assert_eq!(parse_request(&raw), Err(SocksReply::NotAllowed));
    assert_eq!(SocksReply::NotAllowed.bytes()[1], 0x02);
}

#[test]
fn public_and_private_lan_destinations_are_allowed() {
    let allowed = [
        "8.8.8.8",
        "192.168.1.1",
        "10.0.0.5",
        "172.16.3.4",
        "100.64.0.1",
        "2001:db8::1",
        "fd00::1",
        "::ffff:192.168.1.1",
    ];
    for ip in allowed {
        assert_eq!(check_destination(sock(ip, 6881)), Ok(()), "{ip}");
    }
}

#[test]
fn success_reply_encodes_bound_address() {
    let bytes = success_reply(sock("192.0.2.7", 5000));
    assert_eq!(bytes, vec![5, 0, 0, 1, 192, 0, 2, 7, 0x13, 0x88]);
    assert_eq!(success_reply(sock("::1", 1)).len(), 22);
}
