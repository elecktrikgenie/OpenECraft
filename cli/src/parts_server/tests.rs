use super::*;

#[test]
fn only_a_named_server_takes_changes() {
    let none = |_: &str| None;
    let preset = Server::from_settings(&Options::default(), none);
    assert_eq!(preset.endpoint.url, Endpoint::default().url);
    assert!(!preset.chosen);
    let err = preset.writable().unwrap_err();
    assert!(err.starts_with("No parts server chosen") && err.contains(&preset.endpoint.url), "{err}");
    let blank = |_: &str| Some(" ".to_string());
    assert!(!Server::from_settings(&Options::default(), blank).chosen);
    // `--server ""` names none; a token without a named server is not used, and no
    // sign-in goes to the preset.
    assert!(!Server::from_settings(&Options { server: Some(String::new()), ..Default::default() }, none).chosen);
    let token = Options { token: Some("secret".into()), ..Default::default() };
    assert!(Server::from_settings(&token, none).endpoint.token.is_empty());
    let mut preset = preset;
    let err = preset.login("admin", "secret").unwrap_err();
    assert!(err.starts_with("No parts server chosen: sign-in data") && err.contains(&preset.endpoint.url), "{err}");
    let named = Options { server: Some("http://parts.local:8090".into()), ..token };
    assert_eq!(Server::from_settings(&named, none).endpoint.token, "secret");

    let env = |k: &str| (k == "OPENECRAFT_SERVER").then(|| "http://parts.local:8090".to_string());
    let from_env = Server::from_settings(&Options::default(), env);
    assert_eq!(from_env.endpoint.url, "http://parts.local:8090");
    assert!(from_env.writable().is_ok());
    let given = Options { server: Some("http://other:8090".into()), ..Default::default() };
    let from_option = Server::from_settings(&given, env);
    assert_eq!(from_option.endpoint.url, "http://other:8090");
    assert!(from_option.writable().is_ok());
}
