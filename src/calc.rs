//! A small calculator: `+ - * / ^ %`, parentheses, a few functions, `pi` and `e`.

/// Evaluates an expression. Returns `None` for anything that is not math, which
/// includes a lone number: there is nothing to work out.
pub fn eval(text: &str) -> Option<f64> {
    let tokens = tokenize(text)?;
    let is_math = tokens
        .iter()
        .any(|t| matches!(t, Token::Op(_) | Token::Func(_) | Token::Open));
    if !is_math {
        return None;
    }
    let mut parser = Parser {
        tokens: &tokens,
        at: 0,
        depth: 0,
    };
    let value = parser.sum()?;
    (parser.at == tokens.len() && value.is_finite()).then_some(value)
}

/// Formats a result with up to 12 significant digits and no trailing zeros.
pub fn format(value: f64) -> String {
    if value == 0.0 {
        return "0".to_owned();
    }
    let magnitude = value.abs().log10().floor() as i32;
    if !(-9..15).contains(&magnitude) {
        return format!("{value:.6e}");
    }
    let text = format!("{:.*}", (11 - magnitude).clamp(0, 15) as usize, value);
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    }
}

#[derive(Clone, Copy)]
enum Token {
    Number(f64),
    Op(char),
    Func(fn(f64) -> f64),
    Open,
    Close,
}

fn tokenize(text: &str) -> Option<Vec<Token>> {
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let start = i;
        i += 1;
        match c {
            ' ' => {}
            '+' | '-' | '*' | '/' | '^' | '%' => tokens.push(Token::Op(c)),
            '×' => tokens.push(Token::Op('*')),
            '÷' => tokens.push(Token::Op('/')),
            '(' => tokens.push(Token::Open),
            ')' => tokens.push(Token::Close),
            '0'..='9' | '.' | ',' => {
                while i < chars.len() && matches!(chars[i], '0'..='9' | '.' | ',') {
                    i += 1;
                }
                tokens.push(Token::Number(number(&chars[start..i])?));
            }
            _ if c.is_ascii_alphabetic() => {
                while i < chars.len() && chars[i].is_ascii_alphabetic() {
                    i += 1;
                }
                let word: String = chars[start..i].iter().map(char::to_ascii_lowercase).collect();
                tokens.push(match word.as_str() {
                    "x" => Token::Op('*'),
                    "pi" => Token::Number(std::f64::consts::PI),
                    "e" => Token::Number(std::f64::consts::E),
                    "sqrt" => Token::Func(f64::sqrt),
                    "abs" => Token::Func(f64::abs),
                    "sin" => Token::Func(f64::sin),
                    "cos" => Token::Func(f64::cos),
                    "tan" => Token::Func(f64::tan),
                    "ln" => Token::Func(f64::ln),
                    "log" => Token::Func(f64::log10),
                    "round" => Token::Func(f64::round),
                    "floor" => Token::Func(f64::floor),
                    "ceil" => Token::Func(f64::ceil),
                    _ => return None,
                });
            }
            _ => return None,
        }
    }
    Some(tokens)
}

/// Reads `1.5`, `1,5` and `1,000`. A comma followed by groups of exactly three digits
/// separates thousands. Any other single comma is a decimal comma.
fn number(chars: &[char]) -> Option<f64> {
    let text: String = chars.iter().collect();
    if !text.contains(',') {
        return text.parse().ok();
    }
    let whole = text.split('.').next().unwrap_or_default();
    let mut groups = whole.split(',');
    let first = groups.next().unwrap_or_default();
    let thousands = (1..=3).contains(&first.len()) && first != "0" && groups.all(|g| g.len() == 3);
    if thousands {
        text.replace(',', "").parse().ok()
    } else {
        text.replacen(',', ".", 1).parse().ok()
    }
}

struct Parser<'a> {
    tokens: &'a [Token],
    at: usize,
    depth: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<Token> {
        self.tokens.get(self.at).copied()
    }

    fn take(&mut self, op: char) -> bool {
        let found = matches!(self.peek(), Some(Token::Op(o)) if o == op);
        self.at += usize::from(found);
        found
    }

    fn sum(&mut self) -> Option<f64> {
        let mut left = self.product()?;
        loop {
            let sign = if self.take('+') {
                1.0
            } else if self.take('-') {
                -1.0
            } else {
                return Some(left);
            };
            let start = self.at;
            let right = self.product()?;
            // `200 + 10%` adds ten percent of 200, like a pocket calculator.
            let lone_percent = self.at == start + 2 && matches!(self.tokens[start + 1], Token::Op('%'));
            left += sign * if lone_percent { left * right } else { right };
        }
    }

    fn product(&mut self) -> Option<f64> {
        let mut left = self.unary()?;
        loop {
            if self.take('*') {
                left *= self.unary()?;
            } else if self.take('/') {
                left /= self.unary()?;
            } else if self.take('%') {
                left %= self.unary()?;
            } else if matches!(self.peek(), Some(Token::Open | Token::Func(_))) {
                left *= self.unary()?; // `2(3 + 4)`
            } else {
                return Some(left);
            }
        }
    }

    fn unary(&mut self) -> Option<f64> {
        self.depth += 1;
        if self.depth > 100 {
            return None;
        }
        let value = if self.take('-') {
            -self.unary()?
        } else if self.take('+') {
            self.unary()?
        } else {
            self.power()?
        };
        self.depth -= 1;
        Some(value)
    }

    fn power(&mut self) -> Option<f64> {
        let mut base = self.atom()?;
        let ends = matches!(self.tokens.get(self.at + 1), None | Some(Token::Op(_) | Token::Close));
        if ends && self.take('%') {
            base /= 100.0;
        }
        if self.take('^') {
            Some(base.powf(self.unary()?))
        } else {
            Some(base)
        }
    }

    fn atom(&mut self) -> Option<f64> {
        let token = self.peek()?;
        self.at += 1;
        match token {
            Token::Number(n) => Some(n),
            Token::Func(f) => matches!(self.peek(), Some(Token::Open))
                .then(|| self.atom())
                .flatten()
                .map(f),
            Token::Open => {
                self.depth += 1;
                if self.depth > 100 {
                    return None;
                }
                let value = self.sum()?;
                self.depth -= 1;
                let closed = matches!(self.peek(), Some(Token::Close));
                self.at += 1;
                closed.then_some(value)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn calc(text: &str) -> String {
        eval(text).map_or("none".to_owned(), format)
    }

    #[test]
    fn arithmetic_and_precedence() {
        assert_eq!(calc("12*(3+4)"), "84");
        assert_eq!(calc("2+3*4"), "14");
        assert_eq!(calc("2^3^2"), "512");
        assert_eq!(calc("-2^2"), "-4");
        assert_eq!(calc("2^-1"), "0.5");
        assert_eq!(calc("8-3-2"), "3");
        assert_eq!(calc("12x4"), "48");
    }

    #[test]
    fn clean_output() {
        assert_eq!(calc("0.1+0.2"), "0.3");
        assert_eq!(calc("1/3"), "0.333333333333");
        assert_eq!(calc("5-5"), "0");
        assert_eq!(calc("1000000*1000000"), "1000000000000");
        assert_eq!(calc("10^20"), "1.000000e20");
    }

    #[test]
    fn percent() {
        assert_eq!(calc("200*15%"), "30");
        assert_eq!(calc("200+10%"), "220");
        assert_eq!(calc("200-10%"), "180");
        assert_eq!(calc("10 % 3"), "1");
    }

    #[test]
    fn functions_and_constants() {
        assert_eq!(calc("sqrt(16)+1"), "5");
        assert_eq!(calc("2pi"), "none");
        assert_eq!(calc("2*pi"), "6.28318530718");
        assert_eq!(calc("2(3+4)"), "14");
        assert_eq!(calc("round(2.5)"), "3");
    }

    #[test]
    fn commas() {
        assert_eq!(calc("1,5+1"), "2.5");
        assert_eq!(calc("1,000+1"), "1001");
        assert_eq!(calc("1,234.5*2"), "2469");
        assert_eq!(calc("0,125*8"), "1");
    }

    #[test]
    fn not_math() {
        for text in [
            "", "firefox", "2024", "7-zip", "e", "2+", "(2", "2)", "1/0", "1 2+3", "sqrt", "c++", "-", "()",
        ] {
            assert_eq!(eval(text), None, "{text}");
        }
        assert_eq!(eval(&"(".repeat(100_000)), None);
        assert_eq!(eval(&"-".repeat(100_000)), None);
    }
}
