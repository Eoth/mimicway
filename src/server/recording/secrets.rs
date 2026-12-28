//! The credentials a recorded request carries in its query or its body, which no rule may write. Nothing marks them:
//! they are recognised by the name of what holds them, a few by their own form. A field recognised is asked to be there,
//! whatever its value; a text that names one is never compared as a whole.
//!
//! What stands in for a value, from the most certain sign to the least:
//!
//! | The value                                                     | Example                                          |
//! |---------------------------------------------------------------|--------------------------------------------------|
//! | has the form of a credential (`is_secret_text`)               | `Bearer …`, a JWT, `https://user:password@host`  |
//! | is a text that names one beside a value (`names_a_secret`)    | a query, a JSON or GraphQL document in a string  |
//! | is under the name of one (`is_credential_name`)               | `password=…`, `{"apiKey": …}`                    |
//! | is anywhere inside something of such a name                   | `{"password": {"old": …, "new": …}}`             |
//! | is under a name that says nothing, inside a group of them     | `credentials[value]`, but not `auth.username`    |
//! | is paired with such a name                                    | `{"name": "password", "value": …}`               |
//! | is in the security header of an envelope, but for `Username`  | `Envelope/Header/Security/UsernameToken/Nonce`   |
//! | is under a name often given to one, and looks drawn at random | `code=…`, `state=…` (`looks_drawn`)              |
//!
//! What this does not see: a credential under a name that is not in the lists below, in a path, or written by its place
//! alone (`["password", "…"]` read field by field). `tests` crosses the names with the shapes a request gives them, and
//! holds as many ordinary fields that must stay told by their value.
use std::borrow::Cow;
use std::collections::HashSet;

/// Names of a credential, in lower case, letters and digits only.
const NAMES: &[&str] = &[
    "appkey",
    "assertion",
    "auth",
    "authorization",
    "authorizationcode",
    "bearer",
    "cardno",
    "cardnumber",
    "clientassertion",
    "codeverifier",
    "connectionstring",
    "consumerkey",
    "credential",
    "credentials",
    "creditcard",
    "creditcardnumber",
    "cvc2",
    "cvv2",
    "devicecode",
    "encryptionkey",
    "hmac",
    "idtokenhint",
    "mfacode",
    "otpcode",
    "passcode",
    "privatekey",
    "samlresponse",
    "securitycode",
    "senha",
    "sessionkey",
    "sharedkey",
    "sig",
    "signingkey",
    "smscode",
    "subscriptionkey",
    "userpass",
    "verificationcode",
    "xamzcredential",
];
/// Words too short to be looked for inside a name: they make a credential of one that ends with them, the last of its
/// words (`old_pwd`, `dbPass`, `pinCode`), not of `passenger`.
const LAST_WORDS: &[&str] = &[
    "cvc", "cvv", "jwt", "mdp", "otp", "pass", "pin", "pwd", "totp",
];
/// Words that make a credential of any name that holds them (`password_confirmation`, `newPassword`, `JSESSIONID`).
const WORDS: &[&str] = &[
    "accesskey",
    "apikey",
    "authcode",
    "authkey",
    "contrasena",
    "contraseña",
    "csrf",
    "kennwort",
    "motdepasse",
    "passphrase",
    "passwd",
    "password",
    "passwort",
    "secret",
    "sessid",
    "sessionid",
    "wachtwoord",
    "xsrf",
];
/// Ends that make a credential of a name (`access_token`, `X-Amz-Signature`).
const ENDS: &[&str] = &["signature", "token"];
/// The tokens that are no credential: a place in a list.
const PLACE_TOKENS: &[&str] = &[
    "continuationtoken",
    "cursortoken",
    "deltatoken",
    "endtoken",
    "nextcontinuationtoken",
    "nextcursortoken",
    "nextpagetoken",
    "nextsynctoken",
    "nexttoken",
    "pagetoken",
    "paginationtoken",
    "prevpagetoken",
    "previouspagetoken",
    "previoustoken",
    "prevtoken",
    "resumetoken",
    "skiptoken",
    "startingtoken",
    "starttoken",
    "synctoken",
];
/// Names as often given to a plain value (a country's code, the key of a record) as to a credential: the value tells
/// (`looks_drawn`).
const DOUBTFUL_NAMES: &[&str] = &["code", "key", "nonce", "sas", "sid", "state", "ticket"];
/// Names of a group of fields of which some only are credentials: who asks is said there too.
const GROUPS: &[&str] = &[
    "auth",
    "authorization",
    "credential",
    "credentials",
    "usernametoken",
];
/// Names that say nothing of the value they hold: what is around them does.
const PLAIN_VALUES: &[&str] = &["", "content", "data", "plain", "text", "v", "val", "value"];
/// Names under which a field says the name of another one, whose value is beside it.
const NAMING: &[&str] = &[
    "code",
    "field",
    "id",
    "k",
    "key",
    "kind",
    "label",
    "n",
    "name",
    "param",
    "parameter",
    "property",
    "type",
];

/// A longer name tells nothing: a backend may write one of any length, and all it holds would read it again.
pub(super) const MAX_NAME: usize = 64;

/// Letters and digits of a name, in lower case.
fn plain(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn one_of(names: &[&str], name: &str) -> bool {
    names.contains(&name)
}

/// The words of a name, in lower case: `userPwd`, `user_pwd` and `user:pwd` have two.
pub(super) fn words(name: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut after_small = false;
    for c in name.chars() {
        if !c.is_alphanumeric() || (after_small && c.is_uppercase()) {
            words.push(String::new());
        }
        if let Some(word) = words.last_mut().filter(|_| c.is_alphanumeric()) {
            word.extend(c.to_lowercase());
        }
        after_small = c.is_lowercase() || c.is_ascii_digit();
    }
    words.retain(|word| !word.is_empty());
    words
}

/// Whether something of this name is a credential, whatever its case and the signs between its words.
pub(super) fn is_credential_name(name: &str) -> bool {
    let mut words = words(name);
    // `pinCode`, `token_value`, `password2`: what follows the word that tells says nothing more.
    while words.len() > 1 && words.last().is_some_and(|w| w == "code" || says_nothing(w)) {
        let whole = words.concat();
        if is_credential_word(&whole, &words) {
            return true;
        }
        words.pop();
    }
    is_credential_word(&words.concat(), &words)
}

fn is_credential_word(name: &str, words: &[String]) -> bool {
    // `secretary` holds no secret, `passwordless` no password.
    let name = name.replace("secretar", "").replace("passwordless", "");
    let last = words
        .last()
        .map(|word| word.trim_end_matches(|c: char| c.is_ascii_digit()));
    one_of(NAMES, &name)
        || last.is_some_and(|last| one_of(LAST_WORDS, last))
        || WORDS.iter().any(|word| name.contains(word))
        || (ENDS.iter().any(|end| name.ends_with(end)) && !one_of(PLACE_TOKENS, &name))
}

/// Whether a value is the name of a credential: a word or a label (`Mot de passe`), not a sentence about one.
fn says_a_credential_name(value: &str) -> bool {
    value.len() <= 40
        && value.split_whitespace().count() <= 4
        && !value.contains(": ")
        && is_credential_name(value)
}

/// Whether a name is that of a credential and says nothing else: `Password`, where `ResetPassword` is what is asked.
pub(super) fn is_bare_credential_name(name: &str) -> bool {
    let name = plain(name);
    [NAMES, LAST_WORDS, WORDS, ENDS]
        .iter()
        .any(|names| one_of(names, &name))
}

fn is_group(name: &str) -> bool {
    one_of(GROUPS, &plain(name))
}

/// Whether a name says nothing of its value: one of `PLAIN_VALUES`, or a place in a list.
pub(super) fn says_nothing(name: &str) -> bool {
    name.len() <= MAX_NAME
        && (name.bytes().all(|b| b.is_ascii_digit()) || one_of(PLAIN_VALUES, &plain(name)))
}

/// Whether a value looks drawn at random: one long word of letters and digits, of both cases, or a long hexadecimal
/// number. The key of a document (`documents/2024/report-1.pdf`), a reference (`FR-2024-000000001`) or a UUID does not.
pub(super) fn looks_drawn(value: &str) -> bool {
    let bytes = value.as_bytes();
    let word = |b: &u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'~');
    let long_and_mixed = bytes.len() >= 20
        && bytes.iter().any(u8::is_ascii_lowercase)
        && bytes.iter().any(u8::is_ascii_uppercase)
        && bytes.iter().any(u8::is_ascii_digit);
    // The `/`, `+`, `.` of an encoding, only where the length leaves no doubt.
    let encoded = |b: &u8| word(b) || matches!(b, b'/' | b'+' | b'=' | b'.');
    (long_and_mixed && bytes.iter().all(word))
        || (long_and_mixed && bytes.len() >= 40 && bytes.iter().all(encoded))
        || (bytes.len() >= 32 && bytes.iter().all(u8::is_ascii_hexdigit))
}

fn is_doubtful(name: &str, value: &str) -> bool {
    is_doubtful_name(name) && looks_drawn(value)
}

pub(super) fn is_doubtful_name(name: &str) -> bool {
    name.len() <= MAX_NAME && one_of(DOUBTFUL_NAMES, &plain(name))
}

/// Whether a field of this name may say the name of another one, whose value is beside it.
pub(super) fn is_naming(name: &str) -> bool {
    name.len() <= MAX_NAME && one_of(NAMING, &plain(name))
}

/// A value that no credential has, whatever its name: `forgotPassword=true`.
fn is_no_secret(value: &str) -> bool {
    matches!(value, "" | "true" | "false" | "null")
}

/// The names a field is under, from the outermost to its own.
pub(super) type Names<'a> = Vec<&'a str>;

/// The parts of the name of a parameter (`credentials[value]`) or of the path of a field (`/auth/username`).
pub(super) fn names(path: &str) -> Names<'_> {
    path.split(['/', '[', ']', '.', '@'])
        .filter(|part| !part.is_empty())
        .collect()
}

/// The names a field of an XML body is under. The root of a document says what is asked, and so does the operation of an
/// envelope: `ResetPassword` makes no credential of all it holds.
pub(super) fn xml_names(path: &str) -> Names<'_> {
    let inside = path.strip_prefix("Envelope/Body/").unwrap_or(path);
    let mut names = names(inside);
    if names.len() > 1 && !is_bare_credential_name(names[0]) && names[0] != "Envelope" {
        let asked = names.remove(0);
        // Some services wrap the parameters once more: `ResetPassword/ResetPasswordRequest/login`.
        let wrapper = names[0].strip_prefix(asked);
        if names.len() > 1 && matches!(wrapper, Some("Request" | "Input" | "Params")) {
            names.remove(0);
        }
    }
    names
}

/// The fields of one part of a request (its query, its body), read together: a field may say what another one holds.
pub(super) struct Fields<'a> {
    /// Where a field says the name of a credential, whose value is beside it.
    paired: HashSet<Names<'a>>,
    /// The elements of an XML body with an attribute that says it: `<param name="password">`.
    said_by_attribute: HashSet<&'a str>,
    /// What only a request for a token holds: its `code` is one, whatever it looks like.
    oauth: bool,
}

impl<'a> Fields<'a> {
    /// `text` is the XML body these fields come from.
    pub(super) fn of(
        fields: impl Iterator<Item = (Names<'a>, &'a str)>,
        text: Option<&'a str>,
    ) -> Self {
        let mut oauth = false;
        let paired = fields.filter_map(|(mut names, value)| {
            let own = names.pop()?;
            oauth |= matches!(
                plain(own).as_str(),
                "granttype" | "clientid" | "sessionstate"
            );
            (one_of(NAMING, &plain(own)) && says_a_credential_name(value)).then_some(names)
        });
        let paired = paired.collect();
        Self {
            paired,
            said_by_attribute: text.map(named_by_attribute).unwrap_or_default(),
            oauth,
        }
    }

    /// Whether some field of this part is said to be a credential by another one, or by an attribute.
    pub(super) fn any_paired(&self) -> bool {
        !self.paired.is_empty() || !self.said_by_attribute.is_empty()
    }

    /// Whether the field under `names` holds a credential (table at the top of this file).
    pub(super) fn is_secret(&self, names: &[&str], value: &str) -> bool {
        if is_secret_text(value) || names_a_secret(value) {
            return true;
        }
        let Some((own, around)) = names.split_last() else {
            return false;
        };
        if let ["Envelope", "Header", inside @ ..] = around
            && inside.contains(&"Security")
        {
            return *own != "Username";
        }
        if is_no_secret(value) {
            return false;
        }
        if is_credential_name(own)
            || is_doubtful(own, value)
            || (self.oauth && plain(own) == "code" && value.len() >= 10)
            || names
                .iter()
                .any(|name| self.said_by_attribute.contains(name))
        {
            return true;
        }
        // `card[number]`, `api: {"key": …}`: the two say it together.
        if let Some(before) = around.last()
            && one_of(NAMES, &(plain(before) + plain(own).as_str()))
        {
            return true;
        }
        let mut silent = says_nothing(own);
        if silent && self.paired.contains(around) {
            return true;
        }
        for name in around.iter().rev() {
            if (is_credential_name(name) && (silent || !is_group(name)))
                || (silent && is_doubtful(name, value))
            {
                return true;
            }
            silent &= says_nothing(name);
        }
        false
    }
}

/// The elements of an XML text with an attribute whose value is the name of a credential.
fn named_by_attribute(text: &str) -> HashSet<&str> {
    let mut elements = HashSet::new();
    for tag in text.split('<').skip(1) {
        let Some((tag, _)) = tag.split_once('>') else {
            continue;
        };
        let (name, attributes) = tag
            .split_once(|c: char| c.is_whitespace())
            .unwrap_or((tag, ""));
        let pieces: Vec<&str> = attributes.split(['"', '\'']).collect();
        // The name of an attribute, then its value; a namespace is the address of a vocabulary.
        let tells = pieces.as_chunks::<2>().0.iter().any(|pair| {
            !pair[0].trim_start().starts_with("xmlns") && says_a_credential_name(pair[1])
        });
        if tells {
            elements.insert(name.rsplit(':').next().unwrap_or(name));
        }
    }
    elements
}

/// Whether a text is or holds a credential by its form alone: `Bearer` or `Basic` and what follows it, a JWT, an address
/// with a user and a password, a private key.
pub(super) fn is_secret_text(text: &str) -> bool {
    let is_part = |c: char| c.is_ascii_alphanumeric() || "-._~+/=".contains(c);
    let after_scheme = |scheme: &'static str| {
        text.char_indices().filter_map(move |(at, _)| {
            let found = text.get(at..at + scheme.len())?;
            let rest = &text[at + found.len()..];
            found
                .eq_ignore_ascii_case(scheme)
                .then(|| rest.split(|c| !is_part(c)).next().unwrap_or_default())
        })
    };
    let bearer = || {
        after_scheme("bearer ")
            .any(|token| token.len() >= 16 && token.contains(|c: char| c.is_ascii_digit()))
    };
    let basic = || after_scheme("basic ").any(holds_user_and_password);
    let jwt = || {
        text.split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
            .any(|word| {
                word.starts_with("eyJ") && word.len() >= 30 && word.matches('.').count() >= 2
            })
    };
    let user_and_password = || {
        text.split("://").skip(1).any(|address| {
            let end = |c: char| c.is_whitespace() || "/?#\"'<>".contains(c);
            let host = address.split(end).next().unwrap_or_default();
            host.rsplit_once('@')
                .is_some_and(|(user, _)| user.contains(':') && !user.ends_with(':'))
        })
    };
    bearer() || basic() || jwt() || user_and_password() || text.contains("PRIVATE KEY-----")
}

/// Whether a word is `user:password` in base 64.
fn holds_user_and_password(word: &str) -> bool {
    let word = word.trim_end_matches('=');
    let mut bits = 0_u32;
    let mut read = Vec::with_capacity(word.len());
    for (i, b) in word.bytes().enumerate() {
        let digit = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return false,
        };
        bits = (bits << 6 | u32::from(digit)) & 0xffff;
        // Every digit but the first of four ends a byte.
        let left = [6, 4, 2, 0][i % 4];
        if left < 6 {
            read.push((bits >> left) as u8);
        }
    }
    read.contains(&b':') && std::str::from_utf8(&read).is_ok()
}

/// `text` with the characters written by their number or their name in JSON, in an address or in XML (`\u0073`, `%3D`,
/// `&lt;`) written as they are, once; an end of line is a space.
fn unescaped(text: &str) -> Cow<'_, str> {
    if !text.contains(['\\', '%', '&']) {
        return Cow::Borrowed(text);
    }
    let by_number = |digits: Option<&str>, radix: u32| {
        let code = digits.filter(|d| d.bytes().all(|b| b.is_ascii_alphanumeric()))?;
        let code = u8::from_str_radix(code, radix).ok()?;
        (code.is_ascii_graphic() || code == b' ').then_some(char::from(code))
    };
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(['\\', '%', '&']) {
        plain.push_str(&rest[..at]);
        rest = &rest[at..];
        let entity = |rest: &str| {
            // Among its first characters alone: a text of `&` is read once.
            let end = rest.bytes().take(7).position(|b| b == b';')?;
            let name = &rest[1..end];
            let c = match name {
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "amp" => '&',
                _ => match name.strip_prefix("#x") {
                    Some(hex) => by_number(Some(hex), 16)?,
                    None => by_number(name.strip_prefix('#'), 10)?,
                },
            };
            Some((c, name.len() + 2))
        };
        let read = match rest.as_bytes()[0] {
            b'\\' if rest[1..].starts_with("u00") => by_number(rest.get(4..6), 16).map(|c| (c, 6)),
            // An end of line would be read as the first letter of the name after it.
            b'\\' if rest[1..].starts_with(['n', 'r', 't']) => Some((' ', 2)),
            b'%' => by_number(rest.get(1..3), 16).map(|c| (c, 3)),
            b'&' => entity(rest),
            _ => None,
        };
        let (c, length) = read.unwrap_or((char::from(rest.as_bytes()[0]), 1));
        plain.push(c);
        rest = &rest[length..];
    }
    plain.push_str(rest);
    Cow::Owned(plain)
}

/// Whether a text names a credential and may say it: a name followed by `=` or `:`, alone in quotes, or that of an
/// element. A word of a sentence is no name, nor is a variable of a GraphQL query (`$password: String!`), whose value is
/// elsewhere.
pub(super) fn names_a_secret(text: &str) -> bool {
    let once = unescaped(text);
    // A text in another one: `%253D`, a JSON document in a JSON string.
    let twice = unescaped(&once);
    let text: &str = &twice;
    let part_of_name = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.');
    let mut at = 0;
    while let Some(start) = text[at..].find(part_of_name) {
        let start = at + start;
        let length = text[start..].find(|c| !part_of_name(c));
        let end = length.map_or(text.len(), |length| start + length);
        let word = &text[start..end];
        let own = word.rsplit('.').next().unwrap_or(word);
        let tells = is_credential_name(word) || is_credential_name(own);
        // `PIN: 75001` in a sentence is no field, where `password: x` is taken for one.
        let sure = WORDS.iter().any(|sure| plain(own).contains(sure));
        if tells && stands_as_a_name(&text[..start], &text[end..], sure) {
            return true;
        }
        at = end;
    }
    false
}

/// Whether what is between `before` and `after` is there as the name of a value; one that is not `sure` to be that of a
/// credential is followed by `:` in prose too.
fn stands_as_a_name(before: &str, after: &str, sure: bool) -> bool {
    let quotes: &[char] = &['"', '\'', '`'];
    // A value that no credential has, in one of the forms below.
    let said = after.trim_start_matches(|c: char| {
        c.is_whitespace() || quotes.contains(&c) || matches!(c, ':' | '=' | '\\' | '>')
    });
    let end = said.find(|c: char| !c.is_ascii_alphanumeric());
    let said = &said[..end.unwrap_or(said.len())];
    if !said.is_empty() && is_no_secret(said) {
        return false;
    }
    // The name, without the prefix it may have in XML or in a form of JSF.
    let prefix = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.');
    let start = match before.strip_suffix(':') {
        Some(prefixed) => prefixed.trim_end_matches(prefix),
        None => before,
    };
    // In quotes; an element; the text of one.
    if (start.ends_with(quotes) && after.trim_start_matches('\\').starts_with(quotes))
        || start.ends_with('<')
        || (start.ends_with('>') && after.starts_with('<'))
    {
        return true;
    }
    // `password[0]=`, `"password" :`.
    let mut rest = after;
    while let Some((inside, after)) = rest.strip_prefix('[').and_then(|r| {
        let close = r.bytes().take(64).position(|b| b == b']')?;
        Some((&r[..close], &r[close + 1..]))
    }) {
        if inside.contains(['=', ':']) {
            break;
        }
        rest = after;
    }
    let rest =
        rest.trim_start_matches(|c: char| c.is_whitespace() || quotes.contains(&c) || c == '\\');
    if rest.starts_with('=') {
        return true;
    }
    let Some(value) = rest.strip_prefix(':') else {
        return false;
    };
    let value = value.trim_start();
    if before.ends_with('$') {
        // The type of a variable, then the value it has by default, if any.
        let typed = |c: char| c.is_alphanumeric() || matches!(c, '_' | '!' | '[' | ']');
        return value
            .trim_start_matches(typed)
            .trim_start()
            .starts_with('=');
    }
    let argument = before.trim_end().ends_with(['(', ',', '{']);
    !value.starts_with('$')
        && (sure || argument || value.starts_with(quotes) || value.starts_with('\\'))
}

#[cfg(test)]
mod tests;
