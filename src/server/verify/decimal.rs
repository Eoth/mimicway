//! A number as JSON writes it, compared by its value: `42.50`, `42.5` and `4.25e1` are one amount. Exact, whatever its
//! length: a check must not take two long numbers for one because a machine rounds them alike.

/// `digits`, without zeros at either end, times ten to the `exponent`.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Decimal {
    negative: bool,
    digits: String,
    exponent: i64,
}

impl Decimal {
    /// None for a text that is not a JSON number, or whose exponent no number has.
    pub(super) fn parse(text: &str) -> Option<Self> {
        let (negative, unsigned) = match text.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        let (mantissa, exponent) = match unsigned.split_once(['e', 'E']) {
            Some((mantissa, exponent)) => (mantissa, exponent.parse::<i64>().ok()?),
            None => (unsigned, 0),
        };
        let (whole, fraction) = match mantissa.split_once('.') {
            Some((whole, fraction)) if !fraction.is_empty() => (whole, fraction),
            Some(_) => return None,
            None => (mantissa, ""),
        };
        let all_digits = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
        let leading_zero = whole.len() > 1 && whole.starts_with('0');
        if whole.is_empty() || leading_zero || !all_digits(whole) || !all_digits(fraction) {
            return None;
        }
        let digits = format!("{whole}{fraction}");
        let significant = digits.trim_end_matches('0');
        if significant.is_empty() {
            return Some(Self {
                negative: false,
                digits: String::new(),
                exponent: 0,
            });
        }
        let zeros = (digits.len() - significant.len()) as i64;
        let exponent = exponent
            .checked_sub(fraction.len() as i64)?
            .checked_add(zeros)?;
        Some(Self {
            negative,
            digits: significant.trim_start_matches('0').to_string(),
            exponent,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// `mantissa` times ten to the `-scale`, its decimal point moved by `shift` and `zeros` added at the end.
    fn written(mantissa: i64, scale: usize, shift: i64, zeros: usize) -> String {
        let digits = mantissa.unsigned_abs().to_string();
        let digits = format!("{digits:0>width$}", width = scale + 1);
        let (whole, fraction) = digits.split_at(digits.len() - scale);
        let sign = if mantissa < 0 { "-" } else { "" };
        let zeros = "0".repeat(zeros);
        let point = if scale + zeros.len() > 0 { "." } else { "" };
        let exponent = if shift == 0 {
            String::new()
        } else {
            format!("e{shift}")
        };
        format!("{sign}{whole}{point}{fraction}{zeros}{exponent}")
    }

    proptest! {
        #![proptest_config(crate::test_seed::config(2_048, 0x6465_6369_6d61_6c01))]
        #[test]
        fn two_writings_are_equal_when_their_values_are(
            a in -2_000i64..2_000, b in -2_000i64..2_000,
            (scale_a, scale_b) in (0usize..4, 0usize..4),
            (shift_a, shift_b) in (-3i64..4, -3i64..4),
            (zeros_a, zeros_b) in (0usize..3, 0usize..3),
        ) {
            let value = |mantissa: i64, scale: usize, shift: i64| {
                i128::from(mantissa) * 10i128.pow((6 + shift - scale as i64) as u32)
            };
            let first = Decimal::parse(&written(a, scale_a, shift_a, zeros_a));
            let second = Decimal::parse(&written(b, scale_b, shift_b, zeros_b));
            prop_assert!(first.is_some() && second.is_some());
            let equal = value(a, scale_a, shift_a) == value(b, scale_b, shift_b);
            prop_assert_eq!(first == second, equal);
        }
    }

    #[test]
    fn a_long_number_is_not_the_one_a_machine_rounds_it_to() {
        let read = |text| Decimal::parse(text).unwrap();
        assert_ne!(read("9007199254740993"), read("9007199254740992"));
        assert_ne!(read("0.1000000000000000055"), read("0.1"));
        assert_eq!(read("1E+3"), read("1000.0"));
        assert_eq!(read("-0"), read("0.00e9"));
    }

    #[test]
    fn what_json_does_not_write_as_a_number_is_none() {
        for text in [
            "",
            "-",
            "+1",
            "01",
            "1.",
            ".5",
            "1e",
            "1e1.5",
            "0x1",
            "NaN",
            "1 ",
            "1e99999999999999999999",
        ] {
            assert_eq!(Decimal::parse(text), None, "{text}");
        }
    }
}
