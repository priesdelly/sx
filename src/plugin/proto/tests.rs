use super::{ErrorCode, Frame, HelloReply, HostItem, Reply, Request, decode, encode};

#[test]
fn a_request_is_one_line_with_the_version_and_the_id() {
    let line = encode(7, &Request::Sync { fresh: false, hosts: vec![] });
    assert_eq!(line, r#"{"v":1,"id":7,"type":"sync","fresh":false,"hosts":[]}"#);
    let one = HostItem { alias: "web1".into(), source: Some("config".into()), ..HostItem::default() };
    assert_eq!(
        encode(8, &Request::Sync { fresh: false, hosts: vec![one] }),
        r#"{"v":1,"id":8,"type":"sync","fresh":false,"hosts":[{"alias":"web1","source":"config"}]}"#
    );
    let hello = encode(
        1,
        &Request::Hello {
            sx_version: "0.6.0".into(),
            protocols: vec![1],
            transports: vec!["stdio".into()],
            encodings: vec!["json".into(), "msgpack".into()],
        },
    );
    assert_eq!(hello, r#"{"v":1,"id":1,"type":"hello","sx_version":"0.6.0","protocols":[1],"transports":["stdio"],"encodings":["json","msgpack"]}"#);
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
            body: Reply::Hello(HelloReply { protocol: 1, name: "inv".into(), version: String::new(), caps: vec![], transports: vec![], encoding: None })
        }
    );
    let error = decode(br#"{"v":1,"id":2,"type":"error","code":"denied","message":"no"}"#).unwrap();
    assert_eq!(error.body, Reply::Error { code: ErrorCode::Denied, message: "no".into() });
}

#[test]
fn a_reply_that_is_not_valid_is_an_error() {
    assert!(decode(b"not json").is_err());
    assert!(decode(br#"{"v":1,"id":1,"type":"nonsense"}"#).is_err(), "an unknown type");
    assert!(decode(br#"{"v":1,"type":"sync","hosts":[]}"#).is_err(), "no id");
    assert!(decode(br#"{"v":1,"id":1,"type":"sync","hosts":[{"hostname":"x"}]}"#).is_err(), "a host needs an alias");
    let plain = decode(br#"{"v":1,"id":1,"type":"sync","hosts":[]}"#).unwrap();
    assert_eq!(
        plain.body,
        Reply::Sync { hosts: Some(vec![]), stop: false, snippets: None, profiles: None, envs: None },
        "stop is false when it is missing"
    );
    let stop = decode(br#"{"v":1,"id":1,"type":"sync","hosts":[],"stop":true}"#).unwrap();
    assert_eq!(stop.body, Reply::Sync { hosts: Some(vec![]), stop: true, snippets: None, profiles: None, envs: None });
}

#[test]
fn a_host_item_keeps_only_the_fields_it_has() {
    let item = HostItem { alias: "web1".into(), port: Some(22), ..HostItem::default() };
    assert_eq!(serde_json::to_string(&item).unwrap(), r#"{"alias":"web1","port":22}"#);
    let back: HostItem = serde_json::from_str(r#"{"alias":"db1","future":1}"#).unwrap();
    assert!(back.tags.is_empty() && back.hostname.is_none() && back.source.is_none());
}

/// Says if everything in `shown` is in `full`, with the same values. `full` may have more.
fn contains(full: &serde_json::Value, shown: &serde_json::Value) -> bool {
    use serde_json::Value::{Array, Object};
    match (full, shown) {
        (Object(f), Object(s)) => s.iter().all(|(k, v)| f.get(k).is_some_and(|x| contains(x, v))),
        (Array(f), Array(s)) => f.len() == s.len() && f.iter().zip(s).all(|(x, v)| contains(x, v)),
        (f, s) => f == s,
    }
}

/// The messages that the guide shows: the fenced `json` blocks and the inline code that starts a message.
fn guide_messages() -> Vec<String> {
    let text = include_str!("../../../docs/plugins.md");
    let mut out = Vec::new();
    let mut block: Option<String> = None;
    for line in text.lines() {
        if line == "```json" {
            block = Some(String::new());
        } else if line == "```" {
            out.extend(block.take());
        } else if let Some(b) = block.as_mut() {
            b.push_str(line);
        } else {
            let mut rest = line;
            while let Some(start) = rest.find("`{\"v\"") {
                let after = &rest[start + 1..];
                let end = after.find('`').expect("an inline message ends with a backtick");
                out.push(after[..end].to_string());
                rest = &after[end..];
            }
        }
    }
    out
}

#[test]
fn every_message_in_the_guide_is_one_that_sx_reads_or_writes() {
    let messages = guide_messages();
    let json = |t: &str| serde_json::from_str::<serde_json::Value>(t).unwrap();
    assert!(!contains(&json(r#"{"a":1}"#), &json(r#"{"b":1}"#)) && !contains(&json(r#"{"a":1}"#), &json(r#"{"a":2}"#)), "the check can fail");
    assert!(messages.len() >= 10, "the guide shows its messages: {}", messages.len());
    for text in &messages {
        let shown: serde_json::Value = serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON: {e}\n{text}"));
        let as_request = serde_json::from_str::<Frame<Request>>(text).ok().map(|f| serde_json::to_value(f).unwrap());
        let as_reply = serde_json::from_str::<Frame<Reply>>(text).ok().map(|f| serde_json::to_value(f).unwrap());
        let known = [as_request, as_reply].into_iter().flatten().any(|full| contains(&full, &shown));
        assert!(known, "no request or reply of sx has all the fields of this message:\n{text}");
    }
}

#[test]
fn every_message_in_the_guide_survives_messagepack() {
    use super::{Encoding, decode_bytes, encode_bytes};
    let mut checked = 0;
    for text in guide_messages() {
        if let Ok(frame) = serde_json::from_str::<Frame<Request>>(&text) {
            let bytes = encode_bytes(Encoding::Msgpack, frame.id, &frame.body);
            let back = rmp_serde::from_slice::<Frame<Request>>(&bytes).unwrap_or_else(|e| panic!("{e}: {text}"));
            assert_eq!(back, frame, "{text}");
            checked += 1;
        }
        if let Ok(frame) = serde_json::from_str::<Frame<Reply>>(&text) {
            let bytes = rmp_serde::to_vec_named(&frame).unwrap();
            let back = decode_bytes(Encoding::Msgpack, &bytes).unwrap_or_else(|e| panic!("{e}: {text}"));
            assert_eq!(back, frame, "{text}");
            checked += 1;
        }
    }
    assert!(checked >= 12, "the guide shows its messages: {checked}");
}

#[test]
fn an_encoding_has_a_name_that_maps_back() {
    use super::{ENCODINGS, Encoding};
    assert_eq!(Encoding::default(), Encoding::Json);
    for name in ENCODINGS {
        assert_eq!(Encoding::from_name(name).unwrap().name(), *name);
    }
    assert_eq!(Encoding::from_name("xml"), None);
}

#[test]
fn a_message_in_messagepack_with_bad_data_is_an_error_and_not_a_panic() {
    use super::{Encoding, decode_bytes};
    assert!(decode_bytes(Encoding::Msgpack, &[0xc1]).is_err());
    assert!(decode_bytes(Encoding::Msgpack, &[]).is_err());
    assert!(decode_bytes(Encoding::Msgpack, br#"{"v":1}"#).is_err());
}
