use super::number;

pub fn eval(s: &str) -> Option<f64> {
    if s.len() > 4096 {
        return None;
    }
    let mut p = Parser(s);
    let x = p.expr(0, 0)?;
    p.0.trim().is_empty().then_some(x)
}

struct Parser<'a>(&'a str);
impl Parser<'_> {
    fn take(&mut self, c: char) -> bool {
        self.0 = self.0.trim_start();
        if let Some(t) = self.0.strip_prefix(c) {
            self.0 = t;
            true
        } else {
            false
        }
    }
    fn expr(&mut self, min: u8, depth: u8) -> Option<f64> {
        if depth > 40 {
            return None;
        }
        let mut x = if self.take('-') {
            -self.expr(5, depth + 1)?
        } else if self.take('+') {
            self.expr(5, depth + 1)?
        } else {
            let n = self.0.bytes().take_while(u8::is_ascii_alphabetic).count();
            let (name, tail) = self.0.split_at(n);
            self.0 = tail;
            if name == "pi" {
                std::f64::consts::PI
            } else if name == "e" {
                std::f64::consts::E
            } else if self.take('(') {
                let v = self.expr(0, depth + 1)?;
                if !self.take(')') {
                    return None;
                }
                match name {
                    "" => v,
                    "sin" => v.sin(),
                    "cos" => v.cos(),
                    "tan" => v.tan(),
                    "sqrt" => v.sqrt(),
                    "ln" => v.ln(),
                    "abs" => v.abs(),
                    _ => return None,
                }
            } else {
                if n > 0 {
                    return None;
                }
                let k = self
                    .0
                    .bytes()
                    .take_while(|b| b.is_ascii_digit() || b"., ".contains(b))
                    .count();
                let (v, t) = self.0.split_at(k);
                self.0 = t;
                number(v)?
            }
        };
        loop {
            self.0 = self.0.trim_start();
            let Some(op) = self.0.chars().next() else { break };
            let (left, right) = match op {
                '+' | '-' => (1, 2),
                '*' | '/' | '%' => (3, 4),
                '^' => (6, 5),
                _ => break,
            };
            if left < min {
                break;
            }
            self.0 = &self.0[1..];
            let y = self.expr(right, depth + 1)?;
            x = match op {
                '+' => x + y,
                '-' => x - y,
                '*' => x * y,
                '/' if y != 0. => x / y,
                '%' if y != 0. => x % y,
                '^' if x != 0. || y >= 0. => x.powf(y),
                _ => return None,
            };
            if !x.is_finite() {
                return None;
            }
        }
        x.is_finite().then_some(x)
    }
}
