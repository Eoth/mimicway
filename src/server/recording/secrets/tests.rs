// What the crossed tables of `rules::tests` do not reach: the signs a text is read by, one at a time. What
// reading a hostile text costs is the family `recorded-text` of `scale_probe`. The tables judge the names and the shapes through the rules a recording becomes.
use super::*;

#[test]
fn a_name_tells_only_where_it_stands_as_one() {
    for text in [
        "password=x",
        "a&password = x",
        "\"password\" : 1",
        "[\"password\", \"x\"]",
        "{\\\"password\\\":1}",
        "password[0]=x",
        "<s:Password Type='x'>",
        "<key>password</key>",
        "[\"f:pin\", 1]",
        "&lt;password&gt;x",
        "&#60;password&#x3e;x",
        "%3Fpassword%3Dx",
        "%253Fpin%253Dx",
        "pa\\u0073sword: x",
        "user\\npin=x",
        "user.pin=x",
        "log(pin: 12)",
        "pin: \"12\"",
        "query($password: String = \"x\")",
    ] {
        assert!(names_a_secret(text), "{text}");
    }
    for text in [
        "",
        "password",
        "reset the password now",
        "password policy: strict",
        "PIN: 75001",
        "forgotPassword=true&a=1",
        "{\"forgotPassword\": true}",
        "<a:forgotPassword>false</a:forgotPassword>",
        "query($password: String!) { log(password: $password) }",
        "{ user { token } }",
        "100% & \\ %zz &nope; &#999; \\u00",
    ] {
        assert!(!names_a_secret(text), "{text}");
    }
}

#[test]
fn a_credential_is_known_by_its_form() {
    for text in [
        "bearer 0123456789abcdef",
        "x: Basic YTpi",
        "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.x",
        "ftp://a:b@h",
    ] {
        assert!(is_secret_text(text), "{text}");
    }
    for text in [
        "the bearer of this letter",
        "Bearer authorizations-of-the-day",
        "basic subscription",
        "Basic Settings",
        "https://h/a:b@c",
        "https://ada@h/",
        "https://ada:@h/",
        "eyJ.a.b",
        "\u{e9}\u{e9}bearer",
    ] {
        assert!(!is_secret_text(text), "{text}");
    }
}

#[test]
fn a_drawn_value_is_a_long_word_of_mixed_signs() {
    for value in [
        "hZ8kQ2vLx0mN4pR7tWyA",
        "0123456789abcdef0123456789ABCDEF",
        "4/0AX4XfWh-Zk2vLx0mN4pR7tWyA1b2C3d4E5f6G7h8",
    ] {
        assert!(looks_drawn(value), "{value}");
    }
    for value in [
        "hZ8kQ2vLx0mN4pR7tWy",
        "0123456789abcdef0123456789abcde",
        "documents/Report-2024.pdf",
        "FR-2024-000000001-000000002",
        "0b2c7d1e-5a4f-4c3b-9e8d-7f6a5b4c3d2e",
        "Two Words And 20 Letters",
        "",
    ] {
        assert!(!looks_drawn(value), "{value}");
    }
}
