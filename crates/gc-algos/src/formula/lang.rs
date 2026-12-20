//! The formula language: a few lines of arithmetic run for every pixel.
//!
//! ```text
//! // a comment; # also starts one
//! let k = sin(v * 40 + t * 6.28) * 0.5 + 0.5   // a name of your own
//! r = mix(r, k, p1)                            // the outputs: r g b a
//! g *= 0.8
//! b = pickb(4, 0)                              // the pixel 4 to the right
//! ```
//!
//! A statement per line (or `;` between them): `let name = expr`, `name = expr` and
//! `name += expr` (also `-= *= /=`). Numbers are 32-bit floats; a comparison gives 1 or 0,
//! `c ? a : b` picks. There are no loops and no way to reach files: a program always ends,
//! after a fixed number of steps per pixel.
use std::fmt;

/// The names every program has, in their slots.
pub const INPUTS: [&str; 18] = [
    "r", "g", "b", "a", "x", "y", "u", "v", "w", "h", "t", "luma", "seed", "p1", "p2", "p3", "p4",
    "pi",
];
/// The slots of the outputs (`r g b a`): the pixel as it comes, then as the program leaves it.
pub const R: usize = 0;
pub const A: usize = 3;
/// The longest program, in characters.
pub const MAX_LEN: usize = 4000;
/// How deep the values of an expression may pile up.
const MAX_STACK: usize = 64;
/// The most steps a program may take per pixel.
const MAX_OPS: usize = 4096;
/// The most names of its own a program may have.
const MAX_NAMES: usize = 200;
/// How deeply expressions may nest (parentheses, signs): the parser's own depth.
const MAX_NEST: usize = 48;

/// Where a program went wrong: its line and column (from 1) and what is wrong.
#[derive(Clone, Debug, PartialEq)]
pub struct Error {
    pub line: u32,
    pub col: u32,
    pub kind: ErrorKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ErrorKind {
    /// A character that has no meaning here.
    BadChar(char),
    /// Something else was expected: `)`, `=`, a value, the end of the line…
    Expected(&'static str),
    UnknownName(String),
    UnknownFunction(String),
    /// A function given a wrong number of values; `usage` shows how it is written.
    Args {
        usage: &'static str,
    },
    /// A name that cannot be changed (`x`, `u`, `pi`…).
    ReadOnly(String),
    /// `let` of a name the program already has.
    Taken(String),
    /// The program is too long or too deeply nested.
    TooBig,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: ", self.line)?;
        match &self.kind {
            ErrorKind::BadChar(c) => write!(f, "unexpected \"{c}\""),
            ErrorKind::Expected(w) => write!(f, "expected {w}"),
            ErrorKind::UnknownName(n) => write!(f, "unknown name \"{n}\""),
            ErrorKind::UnknownFunction(n) => write!(f, "unknown function \"{n}\""),
            ErrorKind::Args { usage } => write!(f, "write it as {usage}"),
            ErrorKind::ReadOnly(n) => write!(f, "\"{n}\" cannot be changed"),
            ErrorKind::Taken(n) => write!(f, "\"{n}\" already exists"),
            ErrorKind::TooBig => write!(f, "the formula is too long"),
        }
    }
}

// ---------- Tokens ----------

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f32),
    Name(String),
    /// An operator or punctuation: `+`, `<=`, `(`, `+=`…
    Op(&'static str),
    /// The end of a line (a statement may end there).
    Line,
    End,
}

#[derive(Clone, Debug)]
struct Token {
    tok: Tok,
    line: u32,
    col: u32,
}

const OPS: [&str; 25] = [
    "+=", "-=", "*=", "/=", "<=", ">=", "==", "!=", "&&", "||", "+", "-", "*", "/", "%", "^", "(",
    ")", ",", ";", "=", "<", ">", "!", "?",
];

fn lex(src: &str) -> Result<Vec<Token>, Error> {
    let mut out = Vec::new();
    for (ln, text) in src.lines().enumerate() {
        let line = ln as u32 + 1;
        let chars: Vec<char> = text.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            let col = i as u32 + 1;
            let at = |tok| Token { tok, line, col };
            if c.is_whitespace() {
                i += 1;
            } else if c == '#' || (c == '/' && chars.get(i + 1) == Some(&'/')) {
                break;
            } else if c.is_ascii_digit()
                || (c == '.' && chars.get(i + 1).is_some_and(|d| d.is_ascii_digit()))
            {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                    i += 1;
                }
                // An exponent: 1e-3.
                if i < chars.len() && (chars[i] == 'e' || chars[i] == 'E') {
                    let mut j = i + 1;
                    if j < chars.len() && (chars[j] == '+' || chars[j] == '-') {
                        j += 1;
                    }
                    if j < chars.len() && chars[j].is_ascii_digit() {
                        i = j;
                        while i < chars.len() && chars[i].is_ascii_digit() {
                            i += 1;
                        }
                    }
                }
                let s: String = chars[start..i].iter().collect();
                let v = s.parse::<f32>().map_err(|_| Error {
                    line,
                    col,
                    kind: ErrorKind::Expected("a number"),
                })?;
                out.push(at(Tok::Num(v)));
            } else if c.is_alphabetic() || c == '_' {
                let start = i;
                while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
                out.push(at(Tok::Name(chars[start..i].iter().collect())));
            } else if c == ':' {
                out.push(at(Tok::Op(":")));
                i += 1;
            } else {
                let two: String = chars[i..(i + 2).min(chars.len())].iter().collect();
                let op = OPS.iter().find(|o| two.starts_with(**o)).ok_or(Error {
                    line,
                    col,
                    kind: ErrorKind::BadChar(c),
                })?;
                out.push(at(Tok::Op(op)));
                i += op.len();
            }
        }
        out.push(Token {
            tok: Tok::Line,
            line,
            col: chars.len() as u32 + 1,
        });
    }
    let line = out.last().map_or(1, |t| t.line);
    out.push(Token {
        tok: Tok::End,
        line,
        col: 1,
    });
    Ok(out)
}

// ---------- Program ----------

/// One step of a program: it works on a pile of values.
#[derive(Clone, Copy, Debug)]
enum Op {
    Num(f32),
    Load(u16),
    Store(u16),
    Neg,
    Not,
    Bin(Bin),
    /// `c ? a : b` (all three are worked out).
    Pick,
    F1(fn(f32) -> f32),
    F2(fn(f32, f32) -> f32),
    F3(fn(f32, f32, f32) -> f32),
    /// Smooth noise of 1–3 values.
    Noise(u8),
    /// Random 0…1 from 0–2 values (none — this pixel's own).
    Rand(u8),
    /// A neighbour `(dx, dy)` away: its channel 0–3, or 4 — its brightness.
    Sample(u8),
}

#[derive(Clone, Copy, Debug)]
enum Bin {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
    Lt,
    Gt,
    Le,
    Ge,
    Eq,
    Ne,
    And,
    Or,
}

/// A compiled formula.
#[derive(Clone, Debug)]
pub struct Program {
    ops: Vec<Op>,
    slots: usize,
    /// It looks at other pixels (`pick…`).
    pub samples: bool,
    /// It changes with the animation (`t`).
    pub uses_time: bool,
    /// Which of `r g b a` it sets.
    pub sets: [bool; 4],
}

/// What a running program asks of the picture.
pub trait Env {
    /// The pixel `(dx, dy)` away from the current one, channels 0…1.
    fn sample(&self, dx: f32, dy: f32) -> [f32; 4];
    /// The current pixel's place (for `rand()` without values) and the seed.
    fn cell(&self) -> (u32, u32, u64);
}

/// Floored remainder: `mod(-1, 3)` is 2.
fn fmod(a: f32, b: f32) -> f32 {
    a - b * (a / b).floor()
}

fn hash_f(a: f32, b: f32, seed: u64) -> f32 {
    crate::util::hash2(a.to_bits(), b.to_bits(), seed ^ 0x5EED_F0F0)
}

fn noise3(x: f32, y: f32, z: f32, seed: u64) -> f32 {
    let zi = z.floor();
    let s = z - zi;
    let s = s * s * (3.0 - 2.0 * s);
    let at = |k: f32| crate::util::value_noise(x, y, seed.wrapping_add((zi + k) as i64 as u64));
    let (a, b) = (at(0.0), at(1.0));
    a + (b - a) * s
}

impl Program {
    /// Run for one pixel: `vars` holds the inputs (see [`INPUTS`]) and has room for the
    /// program's own names ([`Program::slots`]); the outputs are left in `vars[R..=A]`.
    pub fn run(&self, vars: &mut [f32], env: &dyn Env) {
        let mut st = [0.0f32; MAX_STACK];
        let mut n = 0usize;
        for op in &self.ops {
            match *op {
                Op::Num(v) => {
                    st[n] = v;
                    n += 1;
                }
                Op::Load(i) => {
                    st[n] = vars[i as usize];
                    n += 1;
                }
                Op::Store(i) => {
                    n -= 1;
                    vars[i as usize] = st[n];
                }
                Op::Neg => st[n - 1] = -st[n - 1],
                Op::Not => st[n - 1] = (st[n - 1] == 0.0) as u8 as f32,
                Op::Bin(b) => {
                    n -= 1;
                    let (x, y) = (st[n - 1], st[n]);
                    st[n - 1] = match b {
                        Bin::Add => x + y,
                        Bin::Sub => x - y,
                        Bin::Mul => x * y,
                        Bin::Div => x / y,
                        Bin::Mod => fmod(x, y),
                        Bin::Pow => x.powf(y),
                        Bin::Lt => (x < y) as u8 as f32,
                        Bin::Gt => (x > y) as u8 as f32,
                        Bin::Le => (x <= y) as u8 as f32,
                        Bin::Ge => (x >= y) as u8 as f32,
                        Bin::Eq => (x == y) as u8 as f32,
                        Bin::Ne => (x != y) as u8 as f32,
                        Bin::And => (x != 0.0 && y != 0.0) as u8 as f32,
                        Bin::Or => (x != 0.0 || y != 0.0) as u8 as f32,
                    };
                }
                Op::Pick => {
                    n -= 2;
                    st[n - 1] = if st[n - 1] != 0.0 { st[n] } else { st[n + 1] };
                }
                Op::F1(f) => st[n - 1] = f(st[n - 1]),
                Op::F2(f) => {
                    n -= 1;
                    st[n - 1] = f(st[n - 1], st[n]);
                }
                Op::F3(f) => {
                    n -= 2;
                    st[n - 1] = f(st[n - 1], st[n], st[n + 1]);
                }
                Op::Noise(k) => {
                    let seed = env.cell().2;
                    let v = match k {
                        1 => crate::util::value_noise(st[n - 1], 0.5, seed),
                        2 => crate::util::value_noise(st[n - 2], st[n - 1], seed),
                        _ => noise3(st[n - 3], st[n - 2], st[n - 1], seed),
                    };
                    n -= k as usize;
                    st[n] = v;
                    n += 1;
                }
                Op::Rand(k) => {
                    let (x, y, seed) = env.cell();
                    let v = match k {
                        0 => crate::util::hash2(x, y, seed ^ 0x5EED_F0F0),
                        1 => hash_f(st[n - 1], 0.0, seed),
                        _ => hash_f(st[n - 2], st[n - 1], seed),
                    };
                    n -= k as usize;
                    st[n] = v;
                    n += 1;
                }
                Op::Sample(c) => {
                    n -= 1;
                    let p = env.sample(st[n - 1], st[n]);
                    st[n - 1] = match c {
                        4 => crate::util::luma([p[0], p[1], p[2]]),
                        c => p[c as usize],
                    };
                }
            }
        }
    }

    /// How many values [`Program::run`] needs in `vars`.
    pub fn slots(&self) -> usize {
        self.slots
    }
}

/// The functions: name, how many values (min, max), what it does.
enum Fun {
    F1(fn(f32) -> f32),
    F2(fn(f32, f32) -> f32),
    F3(fn(f32, f32, f32) -> f32),
    /// `min`/`max` of two or more values.
    Fold(fn(f32, f32) -> f32),
    Noise,
    Rand,
    Sample(u8),
}

fn fun(name: &str) -> Option<(Fun, usize, usize, &'static str)> {
    use Fun::*;
    Some(match name {
        "sin" => (F1(f32::sin), 1, 1, "sin(x)"),
        "cos" => (F1(f32::cos), 1, 1, "cos(x)"),
        "tan" => (F1(f32::tan), 1, 1, "tan(x)"),
        "abs" => (F1(f32::abs), 1, 1, "abs(x)"),
        "floor" => (F1(f32::floor), 1, 1, "floor(x)"),
        "ceil" => (F1(f32::ceil), 1, 1, "ceil(x)"),
        "round" => (F1(f32::round), 1, 1, "round(x)"),
        "fract" => (F1(|x| x - x.floor()), 1, 1, "fract(x)"),
        "sqrt" => (F1(f32::sqrt), 1, 1, "sqrt(x)"),
        "exp" => (F1(f32::exp), 1, 1, "exp(x)"),
        "log" => (F1(f32::ln), 1, 1, "log(x)"),
        "sign" => (
            F1(|x| if x == 0.0 { 0.0 } else { x.signum() }),
            1,
            1,
            "sign(x)",
        ),
        "atan" => (F2(f32::atan2), 2, 2, "atan(y, x)"),
        "pow" => (F2(f32::powf), 2, 2, "pow(x, y)"),
        "mod" => (F2(fmod), 2, 2, "mod(x, y)"),
        "step" => (F2(|e, x| (x >= e) as u8 as f32), 2, 2, "step(edge, x)"),
        "min" => (Fold(f32::min), 2, 16, "min(a, b, …)"),
        "max" => (Fold(f32::max), 2, 16, "max(a, b, …)"),
        "clamp" => (
            F3(|x, lo, hi| x.max(lo).min(hi)),
            3,
            3,
            "clamp(x, low, high)",
        ),
        "mix" => (F3(|a, b, t| a + (b - a) * t), 3, 3, "mix(a, b, amount)"),
        "smoothstep" => (
            F3(|e0, e1, x| {
                let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
                t * t * (3.0 - 2.0 * t)
            }),
            3,
            3,
            "smoothstep(edge0, edge1, x)",
        ),
        "if" => (
            F3(|c, a, b| if c != 0.0 { a } else { b }),
            3,
            3,
            "if(condition, then, else)",
        ),
        "noise" => (Noise, 1, 3, "noise(x[, y[, z]])"),
        "rand" => (Rand, 0, 2, "rand([x[, y]])"),
        "pick" => (Sample(4), 2, 2, "pick(dx, dy)"),
        "pickr" => (Sample(0), 2, 2, "pickr(dx, dy)"),
        "pickg" => (Sample(1), 2, 2, "pickg(dx, dy)"),
        "pickb" => (Sample(2), 2, 2, "pickb(dx, dy)"),
        "picka" => (Sample(3), 2, 2, "picka(dx, dy)"),
        _ => return None,
    })
}

/// The function names, for help and highlighting.
pub const FUNCTIONS: [&str; 29] = [
    "sin",
    "cos",
    "tan",
    "abs",
    "floor",
    "ceil",
    "round",
    "fract",
    "sqrt",
    "exp",
    "log",
    "sign",
    "atan",
    "pow",
    "mod",
    "step",
    "min",
    "max",
    "clamp",
    "mix",
    "smoothstep",
    "if",
    "noise",
    "rand",
    "pick",
    "pickr",
    "pickg",
    "pickb",
    "picka",
];

struct Parser {
    toks: Vec<Token>,
    i: usize,
    /// Inside parentheses lines do not end statements.
    depth: usize,
    /// How deeply the parser is nested now.
    nest: usize,
    names: Vec<String>,
    ops: Vec<Op>,
    /// The pile's height now and at most.
    height: usize,
    tallest: usize,
    samples: bool,
    uses_time: bool,
    sets: [bool; 4],
}

impl Parser {
    fn peek(&mut self) -> &Token {
        while self.depth > 0 && self.toks[self.i].tok == Tok::Line {
            self.i += 1;
        }
        &self.toks[self.i]
    }

    fn next(&mut self) -> Token {
        self.peek();
        let t = self.toks[self.i].clone();
        if t.tok != Tok::End {
            self.i += 1;
        }
        t
    }

    fn err(t: &Token, kind: ErrorKind) -> Error {
        Error {
            line: t.line,
            col: t.col,
            kind,
        }
    }

    fn is_op(&mut self, op: &str) -> bool {
        matches!(&self.peek().tok, Tok::Op(o) if *o == op)
    }

    fn expect(&mut self, op: &'static str, what: &'static str) -> Result<(), Error> {
        let t = self.next();
        match t.tok {
            Tok::Op(o) if o == op => Ok(()),
            _ => Err(Self::err(&t, ErrorKind::Expected(what))),
        }
    }

    /// Add a step: `pops` values leave the pile, `pushes` come on it.
    fn emit(&mut self, op: Op, pops: usize, pushes: usize, at: &Token) -> Result<(), Error> {
        self.height = self.height - pops + pushes;
        self.tallest = self.tallest.max(self.height);
        self.ops.push(op);
        if self.tallest >= MAX_STACK || self.ops.len() > MAX_OPS {
            return Err(Self::err(at, ErrorKind::TooBig));
        }
        Ok(())
    }

    fn slot(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|n| n == name)
    }

    fn program(&mut self) -> Result<(), Error> {
        loop {
            // Empty lines and `;` between statements.
            while matches!(self.peek().tok, Tok::Line) || self.is_op(";") {
                self.next();
            }
            if self.peek().tok == Tok::End {
                return Ok(());
            }
            self.statement()?;
            let t = self.next();
            match t.tok {
                Tok::Line | Tok::End | Tok::Op(";") => {}
                _ => return Err(Self::err(&t, ErrorKind::Expected("the end of the line"))),
            }
        }
    }

    fn statement(&mut self) -> Result<(), Error> {
        let t = self.next();
        let Tok::Name(name) = &t.tok else {
            return Err(Self::err(&t, ErrorKind::Expected("a name")));
        };
        if name == "let" {
            let n = self.next();
            let Tok::Name(new) = n.tok.clone() else {
                return Err(Self::err(&n, ErrorKind::Expected("a name")));
            };
            if self.slot(&new).is_some() || fun(&new).is_some() || new == "let" {
                return Err(Self::err(&n, ErrorKind::Taken(new)));
            }
            if self.names.len() >= MAX_NAMES {
                return Err(Self::err(&n, ErrorKind::TooBig));
            }
            self.expect("=", "\"=\"")?;
            self.expr()?;
            // Named after its value: `let k = k + 1` is not the new k.
            self.names.push(new);
            let i = self.names.len() - 1;
            return self.emit(Op::Store(i as u16), 1, 0, &n);
        }
        let Some(i) = self.slot(name) else {
            return Err(Self::err(&t, ErrorKind::UnknownName(name.clone())));
        };
        if (A + 1..INPUTS.len()).contains(&i) {
            return Err(Self::err(&t, ErrorKind::ReadOnly(name.clone())));
        }
        let a = self.next();
        let bin = match a.tok {
            Tok::Op("=") => None,
            Tok::Op("+=") => Some(Bin::Add),
            Tok::Op("-=") => Some(Bin::Sub),
            Tok::Op("*=") => Some(Bin::Mul),
            Tok::Op("/=") => Some(Bin::Div),
            _ => return Err(Self::err(&a, ErrorKind::Expected("\"=\""))),
        };
        if let Some(b) = bin {
            self.emit(Op::Load(i as u16), 0, 1, &t)?;
            self.expr()?;
            self.emit(Op::Bin(b), 2, 1, &t)?;
        } else {
            self.expr()?;
        }
        if i <= A {
            self.sets[i] = true;
        }
        self.emit(Op::Store(i as u16), 1, 0, &t)
    }

    /// Go one level deeper (an expression, a sign), within [`MAX_NEST`].
    fn nested(&mut self, f: fn(&mut Self) -> Result<(), Error>) -> Result<(), Error> {
        if self.nest >= MAX_NEST {
            let t = self.peek().clone();
            return Err(Self::err(&t, ErrorKind::TooBig));
        }
        self.nest += 1;
        let r = f(self);
        self.nest -= 1;
        r
    }

    fn expr(&mut self) -> Result<(), Error> {
        self.nested(Self::ternary)
    }

    fn ternary(&mut self) -> Result<(), Error> {
        self.or()?;
        if self.is_op("?") {
            let t = self.next();
            self.expr()?;
            self.expect(":", "\":\"")?;
            self.expr()?;
            self.emit(Op::Pick, 3, 1, &t)?;
        }
        Ok(())
    }

    /// One level of left-associative operators.
    fn level(
        &mut self,
        ops: &[(&str, Bin)],
        lower: fn(&mut Self) -> Result<(), Error>,
    ) -> Result<(), Error> {
        lower(self)?;
        loop {
            let found = ops.iter().find(|(o, _)| self.is_op(o)).map(|(_, b)| *b);
            let Some(b) = found else { return Ok(()) };
            let t = self.next();
            lower(self)?;
            self.emit(Op::Bin(b), 2, 1, &t)?;
        }
    }

    fn or(&mut self) -> Result<(), Error> {
        self.level(&[("||", Bin::Or)], Self::and)
    }
    fn and(&mut self) -> Result<(), Error> {
        self.level(&[("&&", Bin::And)], Self::cmp)
    }
    fn cmp(&mut self) -> Result<(), Error> {
        self.level(
            &[
                ("==", Bin::Eq),
                ("!=", Bin::Ne),
                ("<=", Bin::Le),
                (">=", Bin::Ge),
                ("<", Bin::Lt),
                (">", Bin::Gt),
            ],
            Self::sum,
        )
    }
    fn sum(&mut self) -> Result<(), Error> {
        self.level(&[("+", Bin::Add), ("-", Bin::Sub)], Self::product)
    }
    fn product(&mut self) -> Result<(), Error> {
        self.level(
            &[("*", Bin::Mul), ("/", Bin::Div), ("%", Bin::Mod)],
            Self::unary,
        )
    }

    fn unary(&mut self) -> Result<(), Error> {
        self.nested(Self::signed)
    }

    fn signed(&mut self) -> Result<(), Error> {
        // A line may break after an operator.
        while self.peek().tok == Tok::Line {
            self.i += 1;
        }
        if self.is_op("-") || self.is_op("!") || self.is_op("+") {
            let t = self.next();
            self.unary()?;
            match t.tok {
                Tok::Op("-") => self.emit(Op::Neg, 1, 1, &t)?,
                Tok::Op("!") => self.emit(Op::Not, 1, 1, &t)?,
                _ => {}
            }
            return Ok(());
        }
        self.power()
    }

    fn power(&mut self) -> Result<(), Error> {
        self.atom()?;
        if self.is_op("^") {
            let t = self.next();
            // Right to left, and over a sign: 2^-1, 2^3^2 = 2^9.
            self.unary()?;
            self.emit(Op::Bin(Bin::Pow), 2, 1, &t)?;
        }
        Ok(())
    }

    fn atom(&mut self) -> Result<(), Error> {
        let t = self.next();
        match t.tok.clone() {
            Tok::Num(v) => self.emit(Op::Num(v), 0, 1, &t),
            Tok::Op("(") => {
                self.depth += 1;
                self.expr()?;
                self.expect(")", "\")\"")?;
                self.depth -= 1;
                Ok(())
            }
            Tok::Name(n) if self.is_op("(") => self.call(&n, &t),
            Tok::Name(n) if fun(&n).is_some() => Err(Self::err(&t, ErrorKind::Expected("\"(\""))),
            Tok::Name(n) => {
                let i = self
                    .slot(&n)
                    .ok_or_else(|| Self::err(&t, ErrorKind::UnknownName(n.clone())))?;
                if n == "t" {
                    self.uses_time = true;
                }
                if n == "pi" {
                    return self.emit(Op::Num(std::f32::consts::PI), 0, 1, &t);
                }
                self.emit(Op::Load(i as u16), 0, 1, &t)
            }
            _ => Err(Self::err(&t, ErrorKind::Expected("a value"))),
        }
    }

    fn call(&mut self, name: &str, at: &Token) -> Result<(), Error> {
        let (f, lo, hi, usage) =
            fun(name).ok_or_else(|| Self::err(at, ErrorKind::UnknownFunction(name.into())))?;
        self.next(); // (
        self.depth += 1;
        let mut n = 0;
        if !self.is_op(")") {
            loop {
                self.expr()?;
                n += 1;
                if !self.is_op(",") {
                    break;
                }
                self.next();
            }
        }
        self.expect(")", "\")\"")?;
        self.depth -= 1;
        if n < lo || n > hi {
            return Err(Self::err(at, ErrorKind::Args { usage }));
        }
        match f {
            Fun::F1(f) => self.emit(Op::F1(f), 1, 1, at),
            Fun::F2(f) => self.emit(Op::F2(f), 2, 1, at),
            Fun::F3(f) => self.emit(Op::F3(f), 3, 1, at),
            Fun::Fold(f) => {
                for _ in 1..n {
                    self.emit(Op::F2(f), 2, 1, at)?;
                }
                Ok(())
            }
            Fun::Noise => self.emit(Op::Noise(n as u8), n, 1, at),
            Fun::Rand => self.emit(Op::Rand(n as u8), n, 1, at),
            Fun::Sample(c) => {
                self.samples = true;
                self.emit(Op::Sample(c), 2, 1, at)
            }
        }
    }
}

/// Compile a formula.
pub fn compile(src: &str) -> Result<Program, Error> {
    if src.chars().count() > MAX_LEN {
        return Err(Error {
            line: 1,
            col: 1,
            kind: ErrorKind::TooBig,
        });
    }
    let mut p = Parser {
        toks: lex(src)?,
        i: 0,
        depth: 0,
        nest: 0,
        names: INPUTS.iter().map(|s| s.to_string()).collect(),
        ops: Vec::new(),
        height: 0,
        tallest: 0,
        samples: false,
        uses_time: false,
        sets: [false; 4],
    };
    p.program()?;
    Ok(Program {
        ops: p.ops,
        slots: p.names.len(),
        samples: p.samples,
        uses_time: p.uses_time,
        sets: p.sets,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture whose every pixel is the same; `sample` returns where it was asked.
    struct Flat;
    impl Env for Flat {
        fn sample(&self, dx: f32, dy: f32) -> [f32; 4] {
            [dx, dy, 0.25, 1.0]
        }
        fn cell(&self) -> (u32, u32, u64) {
            (3, 4, 7)
        }
    }

    /// Run `src` on a pixel (0.5, 0.25, 0.75, 1) at x 3, y 4 and return `r g b a`.
    fn run(src: &str) -> [f32; 4] {
        let p = compile(src).unwrap_or_else(|e| panic!("{src}: {e}"));
        let mut v = vec![0.0; p.slots()];
        v[..INPUTS.len()].copy_from_slice(&[
            0.5, 0.25, 0.75, 1.0, 3.0, 4.0, 0.3, 0.4, 10.0, 10.0, 0.0, 0.4, 7.0, 0.1, 0.2, 0.3,
            0.4, 0.0,
        ]);
        p.run(&mut v, &Flat);
        [v[0], v[1], v[2], v[3]]
    }

    fn err(src: &str) -> Error {
        compile(src).expect_err(src)
    }

    #[test]
    fn arithmetic_follows_the_usual_order() {
        assert_eq!(run("r = 1 + 2 * 3")[0], 7.0);
        assert_eq!(run("r = (1 + 2) * 3")[0], 9.0);
        assert_eq!(run("r = -2 ^ 2")[0], -4.0);
        assert_eq!(run("r = 2 ^ 3 ^ 2")[0], 512.0);
        assert_eq!(run("r = 2 ^ -1")[0], 0.5);
        assert_eq!(run("r = 10 - 4 - 3")[0], 3.0);
        assert_eq!(run("r = -7 % 3")[0], 2.0);
        assert_eq!(run("r = 1 < 2 && 3 > 4 || 5 == 5")[0], 1.0);
        assert_eq!(run("r = !0 + !3")[0], 1.0);
        assert_eq!(run("r = 0 ? 5 : 6; g = 2 ? 5 : 6")[..2], [6.0, 5.0]);
        assert_eq!(run("r = 1.5e1 + .5")[0], 15.5);
    }

    #[test]
    fn names_inputs_and_outputs() {
        // Untouched outputs keep the pixel.
        assert_eq!(run(""), [0.5, 0.25, 0.75, 1.0]);
        assert_eq!(
            run("let k = x * y\nr = k / 100\ng += 1\nb *= 2\na -= 0.5"),
            [0.12, 1.25, 1.5, 0.5]
        );
        assert_eq!(run("let s = p1 + p2 + p3 + p4; r = s")[0], 1.0);
        assert!((run("r = pi")[0] - std::f32::consts::PI).abs() < 1e-6);
        // A statement over several lines: inside parentheses and after an operator.
        assert_eq!(run("r = (1 +\n 2) *\n 3 # three\n// nothing")[0], 9.0);
    }

    #[test]
    fn functions() {
        assert_eq!(run("r = min(3, 1, 2); g = max(3, 9)")[..2], [1.0, 9.0]);
        assert_eq!(
            run("r = clamp(5, 0, 1); g = mix(0, 10, 0.25)")[..2],
            [1.0, 2.5]
        );
        assert_eq!(
            run("r = step(0.5, 0.7); g = smoothstep(0, 1, 0.5)")[..2],
            [1.0, 0.5]
        );
        assert_eq!(
            run("r = fract(2.25); g = floor(-0.5); b = mod(7, 4)")[..3],
            [0.25, -1.0, 3.0]
        );
        assert_eq!(
            run("r = if(0, 1, 2); g = sign(-3); b = abs(-2)")[..3],
            [2.0, -1.0, 2.0]
        );
        assert_eq!(
            run("r = pickr(2, -1); g = pickg(2, -1); b = pick(0, 0)")[..2],
            [2.0, -1.0]
        );
        // Noise and random numbers stay in 0…1 and repeat.
        let a = run("r = noise(u * 9, v * 9, t); g = rand(); b = rand(x, y)");
        assert!(a[..3].iter().all(|v| (0.0..=1.0).contains(v)), "{a:?}");
        assert_eq!(
            a,
            run("r = noise(u * 9, v * 9, t); g = rand(); b = rand(x, y)")
        );
        let p = compile("b = pickb(1, 0) + t").unwrap();
        assert!(p.samples && p.uses_time && p.sets == [false, false, true, false]);
        assert!(!compile("r = g").unwrap().samples);
    }

    #[test]
    fn mistakes_say_where_and_what() {
        assert_eq!(err("r = 1 +").kind, ErrorKind::Expected("a value"));
        let e = err("let k = 1\nr = q + k");
        assert_eq!(
            (e.line, e.col, e.kind),
            (2, 5, ErrorKind::UnknownName("q".into()))
        );
        assert_eq!(
            err("r = blur(1)").kind,
            ErrorKind::UnknownFunction("blur".into())
        );
        assert_eq!(
            err("r = sin(1, 2)").kind,
            ErrorKind::Args { usage: "sin(x)" }
        );
        assert_eq!(
            err("r = min(1)").kind,
            ErrorKind::Args {
                usage: "min(a, b, …)"
            }
        );
        assert_eq!(err("x = 1").kind, ErrorKind::ReadOnly("x".into()));
        assert_eq!(err("let r = 1").kind, ErrorKind::Taken("r".into()));
        assert_eq!(err("let sin = 1").kind, ErrorKind::Taken("sin".into()));
        assert_eq!(err("r = 1 $").kind, ErrorKind::BadChar('$'));
        assert_eq!(err("r = (1").kind, ErrorKind::Expected("\")\""));
        assert_eq!(
            err("r = 1 2").kind,
            ErrorKind::Expected("the end of the line")
        );
        assert_eq!(err("1 = r").kind, ErrorKind::Expected("a name"));
        // A name exists after its `let`, not in its own value.
        assert_eq!(err("let k = k").kind, ErrorKind::UnknownName("k".into()));
        assert_eq!(err("r = 1 ? 2").kind, ErrorKind::Expected("\":\""));
        assert_eq!(err("r = sin 1").kind, ErrorKind::Expected("\"(\""));
        assert_eq!(
            err(&format!("r = {}1", "(".repeat(900))).kind,
            ErrorKind::TooBig
        );
        assert_eq!(
            err(&format!("r = {}1", "-".repeat(900))).kind,
            ErrorKind::TooBig
        );
        assert_eq!(
            err(&format!("r = {}1", "sin(".repeat(900))).kind,
            ErrorKind::TooBig
        );
        assert_eq!(err(&"r = 1\n".repeat(800)).kind, ErrorKind::TooBig);
        assert_eq!(format!("{}", err("r = q")), "line 1: unknown name \"q\"");
    }

    #[test]
    fn nothing_breaks_on_odd_input() {
        // Whatever is typed, compiling never panics, and a compiled program runs.
        let bits = [
            "r", "=", "(", ")", "1", "+", "-", "^", "?", ":", "let", "k", ",", "\n", "pick", "min",
            "rand", "#", "!", ";", "*=", "0.5", "e", ".", "t",
        ];
        let mut h = 1u64;
        for _ in 0..4000 {
            let mut s = String::new();
            for _ in 0..(h % 14) {
                h = h
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                s.push_str(bits[(h >> 33) as usize % bits.len()]);
                s.push(' ');
            }
            h = h.wrapping_mul(6364136223846793005).wrapping_add(1);
            if let Ok(p) = compile(&s) {
                let mut v = vec![0.5; p.slots()];
                p.run(&mut v, &Flat);
            }
        }
    }
}
