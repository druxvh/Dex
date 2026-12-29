//! Sums, which are cheaper to work out than to ask about: "what is 47 times 19?".

use crate::attention::without_name;
use crate::instant::without_courtesy;

/// What comes before a sum without changing it.
const BEFORE: [&str; 10] = [
    "what is",
    "what's",
    "what\u{2019}s",
    "whats",
    "how much is",
    "how much are",
    "calculate",
    "compute",
    "work out",
    "tell me",
];
const NUMBERS: [&str; 13] = [
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
    "eleven", "twelve",
];
/// Two numbers with a meaning of their own, for whoever asks what they are.
const NAMES: [&str; 9] =
    ["9/11", "9-11", "7/11", "7-11", "24/7", "50/50", "50-50", "20/20", "80/20"];
/// Results beyond this are no longer exact.
const LARGEST: f64 = 1e15;
/// Digits after the point.
const PRECISION: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Part {
    Number(f64),
    Plus,
    Minus,
    Times,
    Over,
    /// "15% of" is 0.15 times.
    PercentOf,
}

/// Returns the answer to a sum in words, or `None` unless every word of `text` belongs to one.
#[must_use]
pub fn answer(text: &str) -> Option<String> {
    let text = without_name(text).trim().trim_end_matches(['?', '.', '!', '=']).to_lowercase();
    let mut text = without_courtesy(text.trim());
    // "120/4" alone can be a date or part of a name. Whoever asks how much it is means the sum.
    let mut is_asked = false;
    while let Some((words, rest)) =
        BEFORE.iter().find_map(|words| Some((words, text.strip_prefix(words)?)))
    {
        text = without_courtesy(rest.strip_prefix(' ')?.trim());
        is_asked |= words.starts_with("how much") || !NAMES.contains(&text);
    }
    let result = sum(&parts(text, is_asked)?)?;
    (result.is_finite() && result.abs() < LARGEST).then(|| {
        let shown = written(result);
        let is_exact = (shown.replace(',', "").parse::<f64>().unwrap_or(result) - result).abs()
            < result.abs().max(1.0) * 1e-12;
        if is_exact { format!("That is {shown}.") } else { format!("That is about {shown}.") }
    })
}

/// Splits a sum into numbers and what is between them. "47*19" has no spaces, and `is_asked` means that
/// this holds for "/" and "-" as well.
fn parts(text: &str, is_asked: bool) -> Option<Vec<Part>> {
    let spaced = text.replace(['*', '\u{d7}'], " times ").replace('+', " plus ");
    let mut spaced = spaced.replace('\u{f7}', " over ").replace('%', " percent ");
    // "12/25/2026" and "737-800" are none, whoever asks.
    let is_pair = match spaced.split_once('-') {
        Some((from, less)) => {
            let [from, less] = [from, less].map(|number| number.trim().parse::<u32>());
            from.is_ok_and(|from| less.is_ok_and(|less| less <= from))
        }
        None => spaced.matches('/').count() == 1,
    };
    if is_asked && is_pair {
        spaced = spaced.replace('/', " / ").replace('-', " - ");
    }
    let mut words = spaced.split_whitespace().peekable();
    let mut parts = Vec::new();
    while let Some(word) = words.next() {
        let mut follows = |next: &str| words.next_if_eq(&next).is_some();
        parts.push(match word {
            "plus" => Part::Plus,
            "minus" | "-" | "\u{2212}" => Part::Minus,
            "times" | "x" => Part::Times,
            "multiplied" if follows("by") => Part::Times,
            "over" | "/" => Part::Over,
            "divided" if follows("by") => Part::Over,
            "percent" if follows("of") => Part::PercentOf,
            _ => Part::Number(number(word)?),
        });
    }
    Some(parts)
}

fn number(word: &str) -> Option<f64> {
    if let Some(number) = NUMBERS.iter().position(|name| *name == word) {
        return u32::try_from(number).ok().map(f64::from);
    }
    let (whole, rest) =
        word.split_once('.').map_or((word, None), |(whole, rest)| (whole, Some(rest)));
    let is_digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    // "1,250" is a number, and "1,2" is two of them.
    let mut groups = whole.split(',');
    let first = groups.next()?;
    let is_grouped = groups.clone().next().is_none() || first.len() <= 3;
    let is_whole = is_digits(first) && groups.all(|group| group.len() == 3 && is_digits(group));
    (is_whole && is_grouped && rest.is_none_or(is_digits))
        .then(|| word.replace(',', "").parse().ok())?
}

/// Works out numbers and signs in turns. Multiplying comes before adding.
fn sum(parts: &[Part]) -> Option<f64> {
    if parts.len() < 3 {
        return None; // a number alone is no sum
    }
    // "50% of 10" is one number, whatever is around it.
    let mut whole: Vec<Part> = Vec::with_capacity(parts.len());
    for &part in parts {
        if let (Part::Number(of), [.., Part::Number(_), Part::PercentOf]) = (part, &whole[..]) {
            whole.pop();
            if let Some(Part::Number(percent)) = whole.last_mut() {
                *percent *= of / 100.0;
            }
        } else {
            whole.push(part);
        }
    }
    let parts = &whole[..];
    let (&Part::Number(first), rest) = parts.split_first()? else { return None };
    let (pairs, []) = rest.as_chunks::<2>() else { return None };
    let (mut total, mut term) = (0.0, first);
    for pair in pairs {
        let [sign, Part::Number(number)] = *pair else { return None };
        match sign {
            Part::Times => term *= number,
            // The model can explain why this has no answer.
            Part::Over if number == 0.0 => return None,
            Part::Over => term /= number,
            Part::Plus | Part::Minus => {
                total += term;
                term = if sign == Part::Plus { number } else { -number };
            }
            Part::PercentOf | Part::Number(_) => return None,
        }
    }
    Some(total + term)
}

/// Writes a number the way people do: 1,250.5.
fn written(number: f64) -> String {
    let digits = format!("{:.PRECISION$}", number.abs());
    let (whole, rest) = digits.split_once('.').unwrap_or((&digits, ""));
    let mut text = String::with_capacity(digits.len() + 6);
    let rest = rest.trim_end_matches('0');
    if number < 0.0 && (whole != "0" || !rest.is_empty()) {
        text.push('-');
    }
    for (index, digit) in whole.char_indices() {
        if index > 0 && (whole.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    if !rest.is_empty() {
        text.push('.');
        text.push_str(rest);
    }
    text
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn sums_are_worked_out() {
        for (text, result) in [
            ("What is 47 times 19?", "That is 893."),
            ("Hey Dex, what's 47 x 19", "That is 893."),
            ("47*19", "That is 893."),
            ("47 \u{d7} 19 =", "That is 893."),
            ("calculate 1,250 plus 250 please", "That is 1,500."),
            ("can you work out 2 + 3 * 4", "That is 14."),
            ("two plus two", "That is 4."),
            ("what is 15% of 80", "That is 12."),
            ("what is 15 percent of 80?", "That is 12."),
            ("100 divided by 50% of 10", "That is 20."),
            ("10% of 20% of 50", "That is 1."),
            ("0.1 + 0.2", "That is 0.3."),
            ("5 minus 12", "That is -7."),
            ("100 divided by 8", "That is 12.5."),
            ("how much is 10 / 3", "That is about 3.333333."),
            ("1000 multiplied by 1000", "That is 1,000,000."),
            ("how much is 120/4?", "That is 30."),
            ("what is 100-20", "That is 80."),
            ("how much is 50/50", "That is 1."),
        ] {
            assert_eq!(answer(text).as_deref(), Some(result), "{text}");
        }
    }

    #[test]
    fn everything_else_is_left_to_the_model() {
        for text in [
            "",
            "what is",
            "47",
            "what is 47",
            "what is 9/11?",
            "what is 24/7",
            "what's 50/50?",
            "what is 12/25/2026",
            "what is 737-800",
            "what's 80/20",
            "call 555-1234",
            "555-1234",
            "2024-12-25",
            "10 over 0",
            "47 times",
            "times 19",
            "47 19",
            "47 times 19 with the Calculator",
            "5 plus 10%",
            "what is 1,2 plus 3",
            "one plus one is how much",
            "what is two plus two in binary",
            "1.2.3 + 4",
            "999999999999999 times 999",
        ] {
            assert_eq!(answer(text), None, "{text}");
        }
    }

    proptest! {
        #[test]
        fn any_text_can_be_read(text in "\\PC{0,60}") {
            let _ = answer(&text);
        }

        #[test]
        fn whole_numbers_are_exact(a in 0_i64..1_000_000, b in 0_i64..1_000_000) {
            let said = |result: i64| {
                answer(&format!("{a} times {b}")).unwrap().replace(',', "")
                    == format!("That is {result}.")
            };
            prop_assert!(said(a * b));
        }
    }
}
