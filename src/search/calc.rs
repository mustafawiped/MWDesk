//! Sums typed into Search ("12*7+3", "200*15%"), worked out (pure).

/// The answer to `text` when it is a sum; `None` for words, a bare number
/// or a sum without an answer (1/0).
pub fn eval(text: &str) -> Option<f64> {
    if is_date(text) {
        return None;
    }
    let mut s = Sum { chars: text.chars().collect(), at: 0, worked: false, depth: 0 };
    let v = s.expr()?;
    s.skip_spaces();
    (s.at == s.chars.len() && s.worked && v.is_finite()).then_some(v)
}

/// "2024-12-12", "12/12/2024": a file is looked for, not a sum.
fn is_date(text: &str) -> bool {
    let text = text.trim();
    ['-', '/', '.'].iter().any(|sep| {
        let parts: Vec<&str> = text.split(*sep).collect();
        let [a, b, c] = parts.as_slice() else { return false };
        if !parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())) {
            return false;
        }
        // Allow year first or last, and both day/month orders.
        let year = |p: &str| matches!(p.len(), 2 | 4);
        let day_month = |x: &str, y: &str| {
            if x.len() > 2 || y.len() > 2 {
                return false;
            }
            let x = x.parse::<u8>().unwrap_or(0);
            let y = y.parse::<u8>().unwrap_or(0);
            (1..=12).contains(&x.min(y)) && x.max(y) <= 31
        };
        (year(a) && day_month(b, c)) || (year(c) && day_month(a, b))
    })
}

/// The answer as written in the result row: no needless zeros.
pub fn shown(v: f64) -> String {
    // Scaling first can add a fractional part to an exact integer.
    let text = format!("{v:.10}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0".into() } else { text.into() }
}

/// Reads a sum from left to right; each level binds tighter than the last.
struct Sum {
    chars: Vec<char>,
    at: usize,
    /// There was something to work out: a bare number is no sum.
    worked: bool,
    /// How deep unary signs and brackets are nested right now.
    depth: usize,
}

/// Deeper than any real sum. The reader calls itself for every sign and
/// bracket, so without a limit "((((..." would overflow the stack.
const MAX_DEPTH: usize = 64;

impl Sum {
    fn skip_spaces(&mut self) {
        while self.chars.get(self.at).is_some_and(|c| c.is_whitespace()) {
            self.at += 1;
        }
    }

    /// The next sign, past spaces.
    fn next(&mut self) -> Option<char> {
        self.skip_spaces();
        self.peek()
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn eat(&mut self, any: &[char]) -> Option<char> {
        let c = self.next().filter(|c| any.contains(c))?;
        self.at += 1;
        Some(c)
    }

    fn expr(&mut self) -> Option<f64> {
        let mut v = self.term()?;
        while let Some(op) = self.eat(&['+', '-']) {
            let r = self.term()?;
            v = if op == '+' { v + r } else { v - r };
            self.worked = true;
        }
        Some(v)
    }

    fn term(&mut self) -> Option<f64> {
        let mut v = self.unary()?;
        while let Some(op) = self.eat(&['*', 'x', 'X', '×', '/', '÷']) {
            let r = self.unary()?;
            v = if matches!(op, '/' | '÷') { v / r } else { v * r };
            self.worked = true;
        }
        Some(v)
    }

    /// A minus in front is taken after the power, as calculators do: -2^2 is -4.
    fn unary(&mut self) -> Option<f64> {
        self.nested(|s| {
            if s.eat(&['-']).is_some() {
                return Some(-s.unary()?);
            }
            s.power()
        })
    }

    /// Runs `f` one level deeper; no answer when that is too deep.
    fn nested(&mut self, f: impl FnOnce(&mut Self) -> Option<f64>) -> Option<f64> {
        if self.depth >= MAX_DEPTH {
            return None;
        }
        self.depth += 1;
        let v = f(self);
        self.depth -= 1;
        v
    }

    /// `^` groups to the right: 2^3^2 is 2^9, and 2^-1 is a half.
    fn power(&mut self) -> Option<f64> {
        let base = self.percent()?;
        if self.eat(&['^']).is_none() {
            return Some(base);
        }
        self.worked = true;
        Some(base.powf(self.unary()?))
    }

    fn percent(&mut self) -> Option<f64> {
        let v = self.atom()?;
        if self.eat(&['%']).is_some() {
            self.worked = true;
            return Some(v / 100.0);
        }
        Some(v)
    }

    fn atom(&mut self) -> Option<f64> {
        if self.eat(&['(']).is_some() {
            let v = self.nested(Self::expr)?;
            self.eat(&[')'])?;
            return Some(v);
        }
        self.skip_spaces();
        let start = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_digit() || c == '.') {
            self.at += 1;
        }
        self.chars[start..self.at].iter().collect::<String>().parse().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn very_deep_brackets_and_signs_give_no_answer_instead_of_a_crash() {
        assert_eq!(eval(&format!("{}1{}", "(".repeat(10_000), ")".repeat(10_000))), None);
        assert_eq!(eval(&format!("{}1", "-".repeat(10_000))), None);
        assert_eq!(eval(&format!("1+{}", "(".repeat(10_000))), None);
        assert_eq!(eval(&format!("2{}", "^-".repeat(10_000))), None);
    }

    #[test]
    fn reasonable_nesting_still_works() {
        assert_eq!(eval(&format!("{}2+3{}", "(".repeat(20), ")".repeat(20))), Some(5.0));
        assert_eq!(eval("--4+1"), Some(5.0));
    }

    #[test]
    fn sums_follow_the_usual_order() {
        assert_eq!(eval("12*7+3"), Some(87.0));
        assert_eq!(eval("(2+3)^2"), Some(25.0));
        assert_eq!(eval("2^3^2"), Some(512.0));
        assert_eq!(eval("-4+10/4"), Some(-1.5));
        assert_eq!(eval(" 1 + 2 * 3 "), Some(7.0));
    }

    #[test]
    fn x_and_the_signs_on_keys_work_too() {
        assert_eq!(eval("6x7"), Some(42.0));
        assert_eq!(eval("6×7"), Some(42.0));
        assert_eq!(eval("42÷6"), Some(7.0));
        assert_eq!(eval("1.5*2"), Some(3.0));
        assert_eq!(eval("15%"), Some(0.15));
        assert_eq!(eval("200*15%"), Some(30.0));
    }

    #[test]
    fn words_and_bare_numbers_are_not_sums() {
        for text in ["42", "-3", "2024 report", "notes", "", "x", "1/0", "(1+2", "1+", "2..5+1", "0^-1"] {
            assert_eq!(eval(text), None, "{text:?}");
        }
    }

    #[test]
    fn a_minus_in_front_is_taken_after_the_power() {
        assert_eq!(eval("-2^2"), Some(-4.0));
        assert_eq!(eval("2^-1"), Some(0.5));
        assert_eq!(eval("(-2)^2"), Some(4.0));
    }

    #[test]
    fn spaces_inside_a_number_make_it_no_sum() {
        assert_eq!(eval("1 2+3"), None);
        assert_eq!(eval(" 12 + 3 "), Some(15.0));
    }

    #[test]
    fn dates_are_looked_for_not_worked_out() {
        for text in ["2024-12-12", "12/12/2024", "2024.12.12", "12-12-24", "31/1/2024", "1/31/2024", "2024-1-31"] {
            assert_eq!(eval(text), None, "{text:?}");
        }
        assert_eq!(eval("10/12"), Some(10.0 / 12.0));
        assert_eq!(eval("2024-12"), Some(2012.0));
    }

    #[test]
    fn chained_sums_that_cannot_be_dates_are_worked_out() {
        assert_eq!(eval("100-20-5"), Some(75.0));
        assert_eq!(eval("100/10/2"), Some(5.0));
        assert_eq!(eval("50-40-10"), Some(0.0));
        assert_eq!(eval("8/2/2"), Some(2.0));
    }

    #[test]
    fn a_large_integer_keeps_its_digits_in_the_result_row() {
        assert_eq!(shown(eval("1000000000000+1").unwrap()), "1000000000001");
    }

    #[test]
    fn answers_are_written_short() {
        assert_eq!(shown(87.0), "87");
        assert_eq!(shown(-1.5), "-1.5");
        assert_eq!(shown(1.0 / 3.0), "0.3333333333");
        assert_eq!(shown(1e20), "100000000000000000000");
        assert_eq!(shown(-0.0), "0");
    }
}
