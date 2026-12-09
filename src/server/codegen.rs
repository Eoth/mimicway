// Short URL codes for groups: the FNV-1a hash of the name in base 36, cut to 5 characters, with an increasing
// discriminant mixed in on a collision. The same name gets the same code on every instance (unless that code is
// already taken), so URLs stay stable when a configuration moves between instances. A code whose address starts like
// one of Mimicway's own routes (`/api…`) is never drawn: no call would reach the services of its group.

const BASE36: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
const CODE_LEN: usize = 5;

// Also used by the seeded script functions (seeded_int, seeded_pick), which need the same stable hash.
pub(crate) fn fnv1a_hash(input: &str) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in input.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn encode_base36(mut value: u64) -> String {
    let mut result = Vec::with_capacity(CODE_LEN);
    for _ in 0..CODE_LEN {
        result.push(BASE36[(value % 36) as usize]);
        value /= 36;
    }
    result.into_iter().map(|b| b as char).collect()
}

pub fn generate_code(name: &str, existing_codes: &[String]) -> String {
    let usable = |code: &str| {
        !crate::server::validation::is_internal_group_code(code)
            && !existing_codes.iter().any(|c| c.eq_ignore_ascii_case(code))
    };
    let base_hash = fnv1a_hash(&name.to_lowercase());
    for discriminant in 0u64..1000 {
        let hash = base_hash.wrapping_add(discriminant);
        let code = encode_base36(hash);
        if usable(&code) {
            return code;
        }
    }
    loop {
        let code = encode_base36(base_hash.wrapping_add(fastrand::u64(..)));
        if usable(&code) {
            return code;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_same_name_same_code() {
        let code1 = generate_code("saber", &[]);
        let code2 = generate_code("saber", &[]);
        assert_eq!(code1, code2);
    }

    #[test]
    fn different_names_different_codes() {
        let code1 = generate_code("alpha", &[]);
        let code2 = generate_code("bravo", &[]);
        assert_ne!(code1, code2);
    }

    #[test]
    fn code_is_5_chars_alphanumeric() {
        let code = generate_code("test-group", &[]);
        assert_eq!(code.len(), 5);
        assert!(code.chars().all(|c| c.is_ascii_alphanumeric()));
    }

    #[test]
    fn avoids_collision_with_existing() {
        let first = generate_code("mygroup", &[]);
        let second = generate_code("mygroup", std::slice::from_ref(&first));
        assert_ne!(first, second);
        assert_eq!(second.len(), 5);
    }

    /// The first name, in the order `g0`, `g1`, …, whose hash alone gives a code that starts with `api`: before the
    /// codes skipped internal routes, it was the code drawn for that name.
    fn name_whose_first_code_is_internal() -> String {
        (0u32..)
            .map(|i| format!("g{i}"))
            .find(|name| encode_base36(fnv1a_hash(name)).starts_with("api"))
            .unwrap()
    }

    #[test]
    fn never_draws_a_code_whose_address_is_an_internal_route() {
        let name = name_whose_first_code_is_internal();
        let code = generate_code(&name, &[]);
        assert!(
            !crate::server::validation::is_internal_group_code(&code),
            "{name} drew {code}"
        );
        assert_eq!(code.len(), 5);
        // The next candidates of that name, all taken: the code still avoids internal routes, and the taken ones.
        let base = fnv1a_hash(&name);
        let taken: Vec<String> = (1u64..1000)
            .map(|d| encode_base36(base.wrapping_add(d)))
            .collect();
        let code = generate_code(&name, &taken);
        assert!(
            !crate::server::validation::is_internal_group_code(&code),
            "{code}"
        );
        assert!(!taken.contains(&code), "{code}");
    }

    #[test]
    fn case_insensitive_collision_check() {
        let first = generate_code("test", &[]);
        let upper = first.to_uppercase();
        let second = generate_code("test", &[upper]);
        assert_ne!(first.to_lowercase(), second.to_lowercase());
    }
}
