use ipnet::IpNet;
use toml::Value;

#[test]
fn cloudflare_trust_is_opt_in_and_requires_origin_authentication() {
    let direct: Value = toml::from_str(include_str!("../deploy/fluxheim.toml")).unwrap();
    let edge: Value = toml::from_str(include_str!("../deploy/fluxheim.cloudflare.toml")).unwrap();
    assert_eq!(direct["include_conf_d"].as_bool(), Some(true));
    assert!(
        direct["server"]["trusted_proxies"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let networks = edge["server"]["trusted_proxies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|cidr| cidr.as_str().unwrap().parse::<IpNet>().unwrap())
        .collect::<Vec<_>>();
    assert!(networks.iter().any(|net| net.addr().is_ipv4()));
    assert!(networks.iter().any(|net| net.addr().is_ipv6()));
    assert!(networks.iter().all(|net| net.prefix_len() != 0));
    let auth = &edge["tls"]["client_auth"];
    assert_eq!(auth["mode"].as_str(), Some("required"));
    assert_eq!(
        auth["ca_path"].as_str(),
        Some("/etc/fluxheim/tls/hashavatar.app/origin-pull-ca.pem")
    );

    // Fluxheim replaces the entire headers table when merging the fragment.
    assert_eq!(direct["headers"]["response"], edge["headers"]["response"]);
    for (profile, strip) in [(&direct, true), (&edge, false)] {
        let request = &profile["headers"]["request"];
        assert_eq!(request["enabled"].as_bool(), Some(true));
        assert_eq!(
            request["strip_inbound_client_ip_headers"].as_bool(),
            Some(strip)
        );
        assert_eq!(request["x_forwarded_for"].as_str(), Some("replace"));
        assert_eq!(request["x_real_ip"].as_bool(), Some(true));
    }
    let removed = edge["headers"]["request"]["remove"].as_array().unwrap();
    for name in [
        "cf-connecting-ip",
        "cf-connecting-ipv6",
        "forwarded",
        "true-client-ip",
    ] {
        assert!(removed.iter().any(|header| header.as_str() == Some(name)));
    }
}
