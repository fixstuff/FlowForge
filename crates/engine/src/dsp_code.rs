//! Zero-allocation per-sample DSP Code compiler & stack VM.
//!
//! Lets users write live custom DSP expressions directly on the schematic
//! (waveshapers, ring-mod, bitcrushers, oscillators, custom filters) that
//! execute natively inside the 48 kHz real-time audio callback with zero heap
//! allocations per sample.
//!
//! Supported syntax (statements separated by newlines or `;`):
//!   `var = expr`
//! Built-in inputs / state / outputs:
//!   `in1`, `in2`      — Blue audio inputs (-1..1)
//!   `p1`, `p2`        — Green control parameter inputs
//!   `sr`, `t`         — sample rate (Hz) and monotonic time (seconds)
//!   `s0`, `s1`, `s2`, `s3` — persistent per-node state registers across samples
//!   `out`             — mono Blue audio output
//! Functions:
//!   `sin(x)`, `cos(x)`, `tanh(x)`, `abs(x)`, `sqrt(x)`, `floor(x)`, `fract(x)`,
//!   `sign(x)`, `min(a,b)`, `max(a,b)`, `clamp(x,lo,hi)`, `pow(a,b)`

use std::collections::HashMap;

pub const MAX_REGS: usize = 24;

// Reserved register slots
pub const REG_IN1: usize = 0;
pub const REG_IN2: usize = 1;
pub const REG_P1: usize = 2;
pub const REG_P2: usize = 3;
pub const REG_SR: usize = 4;
pub const REG_T: usize = 5;
pub const REG_S0: usize = 6;
pub const REG_S1: usize = 7;
pub const REG_S2: usize = 8;
pub const REG_S3: usize = 9;
pub const REG_OUT: usize = 10;
const FIRST_LOCAL_REG: usize = 11;

#[derive(Debug, Clone)]
pub enum DspInstr {
    PushConst(f32),
    LoadReg(usize),
    StoreReg(usize),
    Neg,
    Add,
    Sub,
    Mul,
    Div,
    Sin,
    Cos,
    Tanh,
    Abs,
    Sqrt,
    Floor,
    Fract,
    Sign,
    Min,
    Max,
    Pow,
    Clamp,
}

#[derive(Debug, Clone, Default)]
pub struct CompiledDspProgram {
    pub code: Vec<DspInstr>,
}

impl CompiledDspProgram {
    /// Execute one sample with zero heap allocations.
    #[inline]
    pub fn run_sample(
        &self,
        in1: f32,
        in2: f32,
        p1: f32,
        p2: f32,
        sr: f32,
        t: f32,
        state: &mut [f32; 4],
    ) -> f32 {
        let mut regs = [0.0f32; MAX_REGS];
        regs[REG_IN1] = in1;
        regs[REG_IN2] = in2;
        regs[REG_P1] = p1;
        regs[REG_P2] = p2;
        regs[REG_SR] = sr;
        regs[REG_T] = t;
        regs[REG_S0] = state[0];
        regs[REG_S1] = state[1];
        regs[REG_S2] = state[2];
        regs[REG_S3] = state[3];
        regs[REG_OUT] = in1;

        let mut stack = [0.0f32; 32];
        let mut sp = 0usize;

        for instr in &self.code {
            match *instr {
                DspInstr::PushConst(c) => {
                    if sp < stack.len() {
                        stack[sp] = c;
                        sp += 1;
                    }
                }
                DspInstr::LoadReg(r) => {
                    if sp < stack.len() {
                        stack[sp] = regs[r];
                        sp += 1;
                    }
                }
                DspInstr::StoreReg(r) => {
                    if sp > 0 {
                        sp -= 1;
                        regs[r] = stack[sp];
                    }
                }
                DspInstr::Neg => {
                    if sp > 0 {
                        stack[sp - 1] = -stack[sp - 1];
                    }
                }
                DspInstr::Add => {
                    if sp >= 2 {
                        sp -= 1;
                        stack[sp - 1] += stack[sp];
                    }
                }
                DspInstr::Sub => {
                    if sp >= 2 {
                        sp -= 1;
                        stack[sp - 1] -= stack[sp];
                    }
                }
                DspInstr::Mul => {
                    if sp >= 2 {
                        sp -= 1;
                        stack[sp - 1] *= stack[sp];
                    }
                }
                DspInstr::Div => {
                    if sp >= 2 {
                        sp -= 1;
                        let d = stack[sp];
                        stack[sp - 1] = if d.abs() < 1e-12 { 0.0 } else { stack[sp - 1] / d };
                    }
                }
                DspInstr::Sin => {
                    if sp > 0 {
                        stack[sp - 1] = stack[sp - 1].sin();
                    }
                }
                DspInstr::Cos => {
                    if sp > 0 {
                        stack[sp - 1] = stack[sp - 1].cos();
                    }
                }
                DspInstr::Tanh => {
                    if sp > 0 {
                        stack[sp - 1] = stack[sp - 1].tanh();
                    }
                }
                DspInstr::Abs => {
                    if sp > 0 {
                        stack[sp - 1] = stack[sp - 1].abs();
                    }
                }
                DspInstr::Sqrt => {
                    if sp > 0 {
                        stack[sp - 1] = stack[sp - 1].max(0.0).sqrt();
                    }
                }
                DspInstr::Floor => {
                    if sp > 0 {
                        stack[sp - 1] = stack[sp - 1].floor();
                    }
                }
                DspInstr::Fract => {
                    if sp > 0 {
                        stack[sp - 1] = stack[sp - 1].fract();
                    }
                }
                DspInstr::Sign => {
                    if sp > 0 {
                        let v = stack[sp - 1];
                        stack[sp - 1] = if v > 0.0 { 1.0 } else if v < 0.0 { -1.0 } else { 0.0 };
                    }
                }
                DspInstr::Min => {
                    if sp >= 2 {
                        sp -= 1;
                        stack[sp - 1] = stack[sp - 1].min(stack[sp]);
                    }
                }
                DspInstr::Max => {
                    if sp >= 2 {
                        sp -= 1;
                        stack[sp - 1] = stack[sp - 1].max(stack[sp]);
                    }
                }
                DspInstr::Pow => {
                    if sp >= 2 {
                        sp -= 1;
                        stack[sp - 1] = stack[sp - 1].powf(stack[sp]);
                    }
                }
                DspInstr::Clamp => {
                    if sp >= 3 {
                        let hi = stack[sp - 1];
                        let lo = stack[sp - 2];
                        let x = stack[sp - 3];
                        sp -= 2;
                        stack[sp - 1] = x.clamp(lo.min(hi), lo.max(hi));
                    }
                }
            }
        }

        state[0] = sanitize(regs[REG_S0]);
        state[1] = sanitize(regs[REG_S1]);
        state[2] = sanitize(regs[REG_S2]);
        state[3] = sanitize(regs[REG_S3]);
        sanitize(regs[REG_OUT]).clamp(-4.0, 4.0)
    }
}

#[inline]
fn sanitize(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f32),
    Ident(String),
    Plus,
    Minus,
    Star,
    Slash,
    LParen,
    RParen,
    Comma,
    Eq,
    Sep,
}

fn tokenize(src: &str) -> Result<Vec<Tok>, String> {
    let mut out = Vec::new();
    for raw_line in src.lines() {
        let line = raw_line.split("//").next().unwrap_or(raw_line);
        let bytes = line.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let c = bytes[i] as char;
            if c.is_whitespace() {
                i += 1;
                continue;
            }
            match c {
                '+' => { out.push(Tok::Plus); i += 1; }
                '-' => { out.push(Tok::Minus); i += 1; }
                '*' => { out.push(Tok::Star); i += 1; }
                '/' => { out.push(Tok::Slash); i += 1; }
                '(' => { out.push(Tok::LParen); i += 1; }
                ')' => { out.push(Tok::RParen); i += 1; }
                ',' => { out.push(Tok::Comma); i += 1; }
                '=' => { out.push(Tok::Eq); i += 1; }
                ';' => { out.push(Tok::Sep); i += 1; }
                c if c.is_ascii_digit() || c == '.' => {
                    let start = i;
                    while i < bytes.len() && ((bytes[i] as char).is_ascii_digit() || bytes[i] == b'.') {
                        i += 1;
                    }
                    let num_s = &line[start..i];
                    let val = num_s
                        .parse::<f32>()
                        .map_err(|_| format!("Invalid number '{}'", num_s))?;
                    out.push(Tok::Num(val));
                }
                c if c.is_ascii_alphabetic() || c == '_' => {
                    let start = i;
                    while i < bytes.len() && ((bytes[i] as char).is_ascii_alphanumeric() || bytes[i] == b'_') {
                        i += 1;
                    }
                    out.push(Tok::Ident(line[start..i].to_string()));
                }
                _ => return Err(format!("Unexpected character '{}'", c)),
            }
        }
        out.push(Tok::Sep);
    }
    Ok(out)
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
    regs: HashMap<String, usize>,
    next_local: usize,
    code: Vec<DspInstr>,
}

impl Parser {
    fn new(toks: Vec<Tok>) -> Self {
        let mut regs = HashMap::new();
        for (name, idx) in [
            ("in1", REG_IN1),
            ("in2", REG_IN2),
            ("p1", REG_P1),
            ("p2", REG_P2),
            ("sr", REG_SR),
            ("t", REG_T),
            ("s0", REG_S0),
            ("s1", REG_S1),
            ("s2", REG_S2),
            ("s3", REG_S3),
            ("out", REG_OUT),
        ] {
            regs.insert(name.to_string(), idx);
        }
        Self {
            toks,
            pos: 0,
            regs,
            next_local: FIRST_LOCAL_REG,
            code: Vec::new(),
        }
    }

    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn next(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.pos).cloned();
        if t.is_some() {
            self.pos += 1;
        }
        t
    }

    fn alloc_reg(&mut self, name: &str) -> Result<usize, String> {
        if let Some(&idx) = self.regs.get(name) {
            return Ok(idx);
        }
        if self.next_local >= MAX_REGS {
            return Err("Too many local variables (max 13)".into());
        }
        let idx = self.next_local;
        self.next_local += 1;
        self.regs.insert(name.to_string(), idx);
        Ok(idx)
    }

    fn parse_program(&mut self) -> Result<(), String> {
        while let Some(tok) = self.peek() {
            if *tok == Tok::Sep {
                self.pos += 1;
                continue;
            }
            // Statement: `ident = expr`
            let name = match self.next() {
                Some(Tok::Ident(s)) => s,
                other => return Err(format!("Expected variable name, got {:?}", other)),
            };
            match self.next() {
                Some(Tok::Eq) => {}
                other => return Err(format!("Expected '=' after '{}', got {:?}", name, other)),
            }
            self.parse_expr()?;
            let reg = self.alloc_reg(&name)?;
            self.code.push(DspInstr::StoreReg(reg));
            if let Some(Tok::Sep) = self.peek() {
                self.pos += 1;
            }
        }
        Ok(())
    }

    fn parse_expr(&mut self) -> Result<(), String> {
        self.parse_term()?;
        loop {
            match self.peek() {
                Some(Tok::Plus) => {
                    self.pos += 1;
                    self.parse_term()?;
                    self.code.push(DspInstr::Add);
                }
                Some(Tok::Minus) => {
                    self.pos += 1;
                    self.parse_term()?;
                    self.code.push(DspInstr::Sub);
                }
                _ => break,
            }
        }
        Ok(())
    }

    fn parse_term(&mut self) -> Result<(), String> {
        self.parse_unary()?;
        loop {
            match self.peek() {
                Some(Tok::Star) => {
                    self.pos += 1;
                    self.parse_unary()?;
                    self.code.push(DspInstr::Mul);
                }
                Some(Tok::Slash) => {
                    self.pos += 1;
                    self.parse_unary()?;
                    self.code.push(DspInstr::Div);
                }
                _ => break,
            }
        }
        Ok(())
    }

    fn parse_unary(&mut self) -> Result<(), String> {
        if let Some(Tok::Minus) = self.peek() {
            self.pos += 1;
            self.parse_unary()?;
            self.code.push(DspInstr::Neg);
            return Ok(());
        }
        if let Some(Tok::Plus) = self.peek() {
            self.pos += 1;
            return self.parse_unary();
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> Result<(), String> {
        match self.next() {
            Some(Tok::Num(v)) => {
                self.code.push(DspInstr::PushConst(v));
                Ok(())
            }
            Some(Tok::LParen) => {
                self.parse_expr()?;
                match self.next() {
                    Some(Tok::RParen) => Ok(()),
                    _ => Err("Expected closing ')'".into()),
                }
            }
            Some(Tok::Ident(name)) => {
                if let Some(Tok::LParen) = self.peek() {
                    self.pos += 1;
                    let mut argc = 0usize;
                    if self.peek() != Some(&Tok::RParen) {
                        loop {
                            self.parse_expr()?;
                            argc += 1;
                            if self.peek() == Some(&Tok::Comma) {
                                self.pos += 1;
                            } else {
                                break;
                            }
                        }
                    }
                    match self.next() {
                        Some(Tok::RParen) => {}
                        _ => return Err(format!("Expected ')' after {}()", name)),
                    }
                    let instr = match (name.as_str(), argc) {
                        ("sin", 1) => DspInstr::Sin,
                        ("cos", 1) => DspInstr::Cos,
                        ("tanh", 1) => DspInstr::Tanh,
                        ("abs", 1) => DspInstr::Abs,
                        ("sqrt", 1) => DspInstr::Sqrt,
                        ("floor", 1) => DspInstr::Floor,
                        ("fract", 1) => DspInstr::Fract,
                        ("sign", 1) => DspInstr::Sign,
                        ("min", 2) => DspInstr::Min,
                        ("max", 2) => DspInstr::Max,
                        ("pow", 2) => DspInstr::Pow,
                        ("clamp", 3) => DspInstr::Clamp,
                        _ => return Err(format!("Unknown function '{}({})'", name, argc)),
                    };
                    self.code.push(instr);
                    Ok(())
                } else {
                    match name.as_str() {
                        "pi" | "PI" => {
                            self.code.push(DspInstr::PushConst(std::f32::consts::PI));
                            Ok(())
                        }
                        "tau" | "TAU" => {
                            self.code.push(DspInstr::PushConst(std::f32::consts::TAU));
                            Ok(())
                        }
                        _ => {
                            let r = *self
                                .regs
                                .get(&name)
                                .ok_or_else(|| format!("Unknown variable '{}'", name))?;
                            self.code.push(DspInstr::LoadReg(r));
                            Ok(())
                        }
                    }
                }
            }
            other => Err(format!("Unexpected token {:?}", other)),
        }
    }
}

pub fn compile_dsp_code(src: &str) -> Result<CompiledDspProgram, String> {
    let toks = tokenize(src)?;
    let mut p = Parser::new(toks);
    p.parse_program()?;
    Ok(CompiledDspProgram { code: p.code })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiles_and_runs_waveshaper_with_state() {
        let prog = compile_dsp_code(
            "// Smooth wavefolder + 1-pole state\n\
             s0 = s0 + (in1 - s0) * 0.5\n\
             out = tanh(s0 * (1.0 + p1 * 6.0))\n",
        )
        .unwrap();
        let mut st = [0.0f32; 4];
        let y1 = prog.run_sample(0.8, 0.0, 1.0, 0.0, 48_000.0, 0.0, &mut st);
        let y2 = prog.run_sample(0.8, 0.0, 1.0, 0.0, 48_000.0, 0.0, &mut st);
        assert!(y1 > 0.9 && y2 > y1, "Expected smooth saturating response: y1={} y2={}", y1, y2);
    }
}
