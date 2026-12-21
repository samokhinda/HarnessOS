//! calc — evaluate a small arithmetic expression.
//!
//! Grammar: expr := term (('+'|'-') term)* ; term := factor (('*'|'/'|'%') factor)* ;
//! factor := unary (('^') factor)? ('!')* ; unary := ('-'|'+'|'√')? primary ;
//! Supports Unicode × ÷ −, sqrt via √, power ^ and factorial !.

use serde_json::{json, Value};
use std::io::{self, BufRead, Write};

const MAX_LEN: usize = 512;

fn main() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();

    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let request: Value = match serde_json::from_str(&line) {
            Ok(value) => value,
            Err(err) => {
                let _ = writeln!(out, "{}", error(Value::Null, -32700, format!("parse error: {err}")));
                let _ = out.flush();
                continue;
            }
        };
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        let method = request.get("method").and_then(Value::as_str).unwrap_or("");
        let response = match method {
            "initialize" => Ok(json!({
                "protocolVersion": "harnessos/1",
                "serverInfo": { "name": "calc", "version": env!("CARGO_PKG_VERSION") }
            })),
            "tools/list" => Ok(json!({ "tools": [descriptor()] })),
            "tools/call" => handle_call(request.get("params").cloned().unwrap_or(Value::Null)),
            other => Err((-32601, format!("method not found: {other}"))),
        };
        let payload = match response {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err((code, message)) => error(id, code, message),
        };
        if writeln!(out, "{payload}").is_err() {
            break;
        }
        let _ = out.flush();
    }
}

fn error(id: Value, code: i32, message: String) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn descriptor() -> Value {
    json!({
        "name": "calc",
        "description": "Evaluate an arithmetic expression",
        "inputSchema": {
            "type": "object",
            "properties": { "expression": { "type": "string" } },
            "required": ["expression"],
            "additionalProperties": false
        }
    })
}

fn handle_call(params: Value) -> Result<Value, (i32, String)> {
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    if name != "calc" {
        return Err((-32602, format!("unknown tool '{name}'")));
    }
    let args = params.get("arguments").cloned().unwrap_or(Value::Null);
    let expression = args
        .get("expression")
        .and_then(Value::as_str)
        .ok_or((-32602, "missing 'expression'".to_string()))?;
    if expression.len() > MAX_LEN {
        return Err((-32602, "expression too long".to_string()));
    }
    let value = evaluate(expression).map_err(|err| (-32602, err))?;
    Ok(json!({
        "content": [{ "type": "text", "text": format_value(value) }],
        "isError": false
    }))
}

fn format_value(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

pub fn evaluate(input: &str) -> Result<f64, String> {
    let tokens = tokenize(input)?;
    let mut parser = Parser { tokens, position: 0 };
    let value = parser.expression()?;
    if parser.position != parser.tokens.len() {
        return Err("unexpected trailing tokens".to_string());
    }
    if !value.is_finite() {
        return Err("result is not finite".to_string());
    }
    Ok(value)
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Number(f64),
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Caret,
    Sqrt,
    Bang,
    Open,
    Close,
}

fn normalize(input: &str) -> String {
    input
        .replace('×', "*")
        .replace('÷', "/")
        .replace('−', "-")
        .replace('–', "-")
}

fn tokenize(input: &str) -> Result<Vec<Token>, String> {
    let input = normalize(input);
    let mut chars = input.chars().peekable();
    let mut tokens = Vec::new();
    while let Some(character) = chars.next() {
        match character {
            ' ' | '\t' => {}
            '+' => tokens.push(Token::Plus),
            '-' => tokens.push(Token::Minus),
            '*' => tokens.push(Token::Star),
            '/' => tokens.push(Token::Slash),
            '%' => tokens.push(Token::Percent),
            '^' => tokens.push(Token::Caret),
            '√' => tokens.push(Token::Sqrt),
            '!' => tokens.push(Token::Bang),
            '(' => tokens.push(Token::Open),
            ')' => tokens.push(Token::Close),
            '0'..='9' | '.' => {
                let mut number = String::from(character);
                while let Some(next) = chars.peek() {
                    if next.is_ascii_digit() || *next == '.' {
                        number.push(*next);
                        chars.next();
                    } else {
                        break;
                    }
                }
                let value = number
                    .parse::<f64>()
                    .map_err(|_| format!("invalid number: {number}"))?;
                tokens.push(Token::Number(value));
            }
            other => return Err(format!("unexpected character: {other}")),
        }
    }
    if tokens.is_empty() {
        return Err("empty expression".to_string());
    }
    Ok(tokens)
}

fn factorial(value: f64) -> Result<f64, String> {
    if value < 0.0 || value.fract() != 0.0 || value > 170.0 {
        return Err("factorial requires an integer 0..170".to_string());
    }
    let mut result = 1.0;
    let mut n = value as u64;
    while n > 1 {
        result *= n as f64;
        n -= 1;
    }
    Ok(result)
}

struct Parser {
    tokens: Vec<Token>,
    position: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.position)
    }

    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.position).cloned();
        if token.is_some() {
            self.position += 1;
        }
        token
    }

    fn expression(&mut self) -> Result<f64, String> {
        let mut value = self.term()?;
        while let Some(token) = self.peek().cloned() {
            match token {
                Token::Plus => {
                    self.next();
                    value += self.term()?;
                }
                Token::Minus => {
                    self.next();
                    value -= self.term()?;
                }
                _ => break,
            }
        }
        Ok(value)
    }

    fn term(&mut self) -> Result<f64, String> {
        let mut value = self.factor()?;
        while let Some(token) = self.peek().cloned() {
            match token {
                Token::Star => {
                    self.next();
                    value *= self.factor()?;
                }
                Token::Slash => {
                    self.next();
                    let divisor = self.factor()?;
                    if divisor == 0.0 {
                        return Err("division by zero".to_string());
                    }
                    value /= divisor;
                }
                Token::Percent => {
                    self.next();
                    let divisor = self.factor()?;
                    if divisor == 0.0 {
                        return Err("division by zero".to_string());
                    }
                    value %= divisor;
                }
                _ => break,
            }
        }
        Ok(value)
    }

    fn factor(&mut self) -> Result<f64, String> {
        let mut value = match self.next() {
            Some(Token::Minus) => -self.factor()?,
            Some(Token::Plus) => self.factor()?,
            Some(Token::Sqrt) => self.factor()?.sqrt(),
            Some(Token::Number(value)) => value,
            Some(Token::Open) => {
                let value = self.expression()?;
                match self.next() {
                    Some(Token::Close) => value,
                    _ => return Err("missing ')'".to_string()),
                }
            }
            _ => return Err("unexpected token".to_string()),
        };
        if matches!(self.peek(), Some(Token::Caret)) {
            self.next();
            value = value.powf(self.factor()?);
        }
        while matches!(self.peek(), Some(Token::Bang)) {
            self.next();
            value = factorial(value)?;
        }
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_expressions() {
        assert_eq!(evaluate("2+2").unwrap(), 4.0);
        assert_eq!(evaluate("2 + 3 * 4").unwrap(), 14.0);
        assert_eq!(evaluate("(2 + 3) * 4").unwrap(), 20.0);
        assert_eq!(evaluate("-5 + 10").unwrap(), 5.0);
        assert_eq!(evaluate("7 % 4").unwrap(), 3.0);
        assert_eq!(evaluate("10 / 4").unwrap(), 2.5);
    }

    #[test]
    fn random_expressions_do_not_panic() {
        let mut seed: u64 = 0x1234_9876_5432_1000;
        let iterations: usize = std::env::var("HARNESSOS_FUZZ_ITERATIONS")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(300);
        for _ in 0..iterations {
            let mut input = String::new();
            for _ in 0..32 {
                seed = seed
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                let byte = ((seed >> 33) % 95) as u8 + 32;
                input.push(byte as char);
            }
            let _ = evaluate(&input);
        }
    }

    #[test]
    fn rejects_invalid_input() {
        assert!(evaluate("").is_err());
        assert!(evaluate("1/0").is_err());
        assert!(evaluate("2 +").is_err());
        assert!(evaluate("(1+2").is_err());
        assert!(evaluate("abc").is_err());
    }
}
