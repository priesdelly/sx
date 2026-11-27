use super::{ErrorCode, Frame, HelloReply, HostItem, Reply, Request, decode, encode};

#[test]
fn a_request_is_one_line_with_the_version_and_the_id() {
    let line = encode(7, &Request::Hosts { hosts: vec![] });
    assert_eq!(line, r#"{"v":1,"id":7,"type":"hosts","hosts":[]}"#);
    let one = HostItem { alias: "web1".into(), source: Some("config".into()), ..HostItem::default() };
    assert_eq!(encode(8, &Request::Hosts { hosts: vec![one] }), r#"{"v":1,"id":8,"type":"hosts","hosts":[{"alias":"web1","source":"config"}]}"#);
    let hello = encode(1, &Request::Hello { sx_version: "0.6.0".into(), protocols: vec![1], transports: vec!["stdio".into()] });
    assert_eq!(hello, r#"{"v":1,"id":1,"type":"hello","sx_version":"0.6.0","protocols":[1],"transports":["stdio"]}"#);
}

#[test]
fn a_reply_is_read_and_unknown_fields_are_ignored() {
    let line = br#"{"v":1,"id":1,"type":"hello","protocol":1,"name":"inv","future":true}"#;
    let frame = decode(line).unwrap();
    assert_eq!(
        frame,
        Frame {
            v: 1,
            id: 1,
            body: Reply::Hello(HelloReply { protocol: 1, name: "inv".into(), version: String::new(), caps: vec![], transports: vec![] })
        }
    );
    let error = decode(br#"{"v":1,"id":2,"type":"error","code":"denied","message":"no"}"#).unwrap();
    assert_eq!(error.body, Reply::Error { code: ErrorCode::Denied, message: "no".into() });
}

#[test]
fn a_reply_that_is_not_valid_is_an_error() {
    assert!(decode(b"not json").is_err());
    assert!(decode(br#"{"v":1,"id":1,"type":"nonsense"}"#).is_err(), "an unknown type");
    assert!(decode(br#"{"v":1,"type":"hosts","hosts":[]}"#).is_err(), "no id");
    assert!(decode(br#"{"v":1,"id":1,"type":"hosts","hosts":[{"hostname":"x"}]}"#).is_err(), "a host needs an alias");
    let plain = decode(br#"{"v":1,"id":1,"type":"hosts","hosts":[]}"#).unwrap();
    assert_eq!(plain.body, Reply::Hosts { hosts: vec![], stop: false }, "stop is false when it is missing");
    let stop = decode(br#"{"v":1,"id":1,"type":"hosts","hosts":[],"stop":true}"#).unwrap();
    assert_eq!(stop.body, Reply::Hosts { hosts: vec![], stop: true });
}

#[test]
fn a_host_item_keeps_only_the_fields_it_has() {
    let item = HostItem { alias: "web1".into(), port: Some(22), ..HostItem::default() };
    assert_eq!(serde_json::to_string(&item).unwrap(), r#"{"alias":"web1","port":22}"#);
    let back: HostItem = serde_json::from_str(r#"{"alias":"db1","future":1}"#).unwrap();
    assert!(back.tags.is_empty() && back.hostname.is_none() && back.source.is_none());
}
