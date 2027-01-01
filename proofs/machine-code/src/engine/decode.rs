//! RV64IMC as far as the scripts use it.
use super::terms::Alu;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Op {
    Alu(Alu),
    /// With the immediate as second operand.
    AluImm(Alu),
    Load {
        bytes: i64,
        signed: bool,
    },
    Store {
        bytes: i64,
    },
    Branch(Condition),
    Lui,
    Auipc,
    Jal,
    Jalr,
    Ecall,
    /// Not an instruction, as the padding behind a call that doesn't return.
    Unknown,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Condition {
    Eq,
    Ne,
    Lt,
    Ge,
    Ltu,
    Geu,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Instruction {
    pub op: Op,
    pub rd: usize,
    pub rs1: usize,
    pub rs2: usize,
    pub imm: i64,
    pub length: u64,
}

fn signed(v: u32, bits: u32) -> i64 {
    ((v << (32 - bits)) as i32 >> (32 - bits)) as i64
}

/// The instruction in the lowest bits of `w`.
pub fn decode(w: u32) -> Instruction {
    let length = if w & 3 == 3 { 4 } else { 2 };
    let known = if length == 4 { full(w) } else { compressed(w & 0xffff) };
    known.unwrap_or(Instruction { op: Op::Unknown, rd: 0, rs1: 0, rs2: 0, imm: 0, length })
}

fn full(w: u32) -> Option<Instruction> {
    let bits = |high: u32, low: u32| (w >> low) & ((1 << (high - low + 1)) - 1);
    let (f3, f7) = (bits(14, 12), bits(31, 25));
    let (rd, rs1, rs2) = (bits(11, 7) as usize, bits(19, 15) as usize, bits(24, 20) as usize);
    let (upper, short, shift) = ((w & 0xffff_f000) as i32 as i64, signed(w >> 20, 12), (w >> 20 & 63) as i64);
    use {Alu::*, Condition::*};
    let imm_op = |op, imm| (Op::AluImm(op), rd, rs1, 0, imm);
    let (op, rd, rs1, rs2, imm) = match (w & 0x7f, f3, f7) {
        (0x37, ..) => (Op::Lui, rd, 0, 0, upper),
        (0x17, ..) => (Op::Auipc, rd, 0, 0, upper),
        (0x6f, ..) => {
            let offset = bits(31, 31) << 20 | bits(19, 12) << 12 | bits(20, 20) << 11 | bits(30, 21) << 1;
            (Op::Jal, rd, 0, 0, signed(offset, 21))
        }
        (0x67, 0, _) => (Op::Jalr, rd, rs1, 0, short),
        (0x63, 0 | 1 | 4.., _) => {
            let offset = bits(31, 31) << 12 | bits(7, 7) << 11 | bits(30, 25) << 5 | bits(11, 8) << 1;
            (Op::Branch([Eq, Ne, Eq, Eq, Lt, Ge, Ltu, Geu][f3 as usize]), 0, rs1, rs2, signed(offset, 13))
        }
        (0x03, 0..=6, _) => (Op::Load { bytes: 1 << (f3 & 3), signed: f3 < 3 }, rd, rs1, 0, short),
        (0x23, 0..=3, _) => (Op::Store { bytes: 1 << f3 }, 0, rs1, rs2, signed(f7 << 5 | rd as u32, 12)),
        (0x13, 1, 0 | 1) => imm_op(Sll, shift),
        (0x13, 5, 0 | 1) => imm_op(Srl, shift),
        (0x13, 5, 32 | 33) => imm_op(Sra, shift),
        (0x13, 0 | 2.., _) if f3 != 5 => imm_op([Add, Add, Slt, Sltu, Xor, Xor, Or, And][f3 as usize], short),
        (0x1b, 0, _) => imm_op(Addw, short),
        (0x1b, 1, 0) => imm_op(Sllw, shift),
        (0x1b, 5, 0) => imm_op(Srlw, shift),
        (0x1b, 5, 32) => imm_op(Sraw, shift & 31),
        (0x33, ..) => (Op::Alu(register_op(f3, f7)?), rd, rs1, rs2, 0),
        (0x3b, ..) => (Op::Alu(word_op(f3, f7)?), rd, rs1, rs2, 0),
        _ if w == 0x73 => (Op::Ecall, 0, 0, 0, 0),
        _ => return None,
    };
    Some(Instruction { op, rd, rs1, rs2, imm, length: 4 })
}

fn register_op(f3: u32, f7: u32) -> Option<Alu> {
    use Alu::*;
    Some(match (f3, f7) {
        (0, 0) => Add,
        (0, 32) => Sub,
        (1, 0) => Sll,
        (2, 0) => Slt,
        (3, 0) => Sltu,
        (4, 0) => Xor,
        (5, 0) => Srl,
        (5, 32) => Sra,
        (6, 0) => Or,
        (7, 0) => And,
        (0, 1) => Mul,
        (3, 1) => Mulhu,
        (5, 1) => Divu,
        (7, 1) => Remu,
        _ => return None,
    })
}

fn word_op(f3: u32, f7: u32) -> Option<Alu> {
    use Alu::*;
    Some(match (f3, f7) {
        (0, 0) => Addw,
        (0, 32) => Subw,
        (0, 1) => Mulw,
        (1, 0) => Sllw,
        (5, 0) => Srlw,
        (5, 32) => Sraw,
        _ => return None,
    })
}

/// An instruction of 16 bits.
fn compressed(w: u32) -> Option<Instruction> {
    use Alu::*;
    let b = |high: u32, low: u32| (w >> low) & ((1 << (high - low + 1)) - 1);
    let (rd, rs2, rd8, rs8) = (b(11, 7), b(6, 2), b(4, 2) + 8, b(9, 7) + 8);
    let imm6 = signed(b(12, 12) << 5 | b(6, 2), 6);
    let shift = (b(12, 12) << 5 | b(6, 2)) as i64;
    let (load, store) = (|bytes| Op::Load { bytes, signed: bytes < 8 }, |bytes| Op::Store { bytes });
    let words = (b(12, 10) << 3 | b(6, 6) << 2 | b(5, 5) << 6) as i64;
    let doubles = (b(12, 10) << 3 | b(6, 5) << 6) as i64;
    let (op, rd, rs1, rs2, imm) = match (w & 3, w >> 13) {
        (0, 0) => {
            let imm = b(12, 11) << 4 | b(10, 7) << 6 | b(6, 6) << 2 | b(5, 5) << 3;
            (imm != 0).then_some((Op::AluImm(Add), rd8, 2, 0, imm as i64))?
        }
        (0, 2) => (load(4), rd8, rs8, 0, words),
        (0, 3) => (load(8), rd8, rs8, 0, doubles),
        (0, 6) => (store(4), 0, rs8, rd8, words),
        (0, 7) => (store(8), 0, rs8, rd8, doubles),
        (1, 0) => (Op::AluImm(Add), rd, rd, 0, imm6),
        (1, 1) if rd != 0 => (Op::AluImm(Addw), rd, rd, 0, imm6),
        (1, 2) => (Op::AluImm(Add), rd, 0, 0, imm6),
        (1, 3) if rd == 2 => {
            let imm = signed(b(12, 12) << 9 | b(4, 3) << 7 | b(5, 5) << 6 | b(2, 2) << 5 | b(6, 6) << 4, 10);
            (imm != 0).then_some((Op::AluImm(Add), 2, 2, 0, imm))?
        }
        (1, 3) if imm6 != 0 => (Op::Lui, rd, 0, 0, imm6 << 12),
        (1, 4) => match (b(11, 10), b(12, 12), b(6, 5)) {
            (0, ..) => (Op::AluImm(Srl), rs8, rs8, 0, shift),
            (1, ..) => (Op::AluImm(Sra), rs8, rs8, 0, shift),
            (2, ..) => (Op::AluImm(And), rs8, rs8, 0, imm6),
            (_, 0, n) => (Op::Alu([Sub, Xor, Or, And][n as usize]), rs8, rs8, rd8, 0),
            (_, _, n) => (Op::Alu(*[Subw, Addw].get(n as usize)?), rs8, rs8, rd8, 0),
        },
        (1, 5) => {
            let high = b(12, 12) << 11 | b(8, 8) << 10 | b(10, 9) << 8 | b(6, 6) << 7 | b(7, 7) << 6;
            (Op::Jal, 0, 0, 0, signed(high | b(2, 2) << 5 | b(11, 11) << 4 | b(5, 3) << 1, 12))
        }
        (1, f3 @ (6 | 7)) => {
            let imm = b(12, 12) << 8 | b(6, 5) << 6 | b(2, 2) << 5 | b(11, 10) << 3 | b(4, 3) << 1;
            (Op::Branch(if f3 == 6 { Condition::Eq } else { Condition::Ne }), 0, rs8, 0, signed(imm, 9))
        }
        (2, 0) => (Op::AluImm(Sll), rd, rd, 0, shift),
        (2, 2) if rd != 0 => (load(4), rd, 2, 0, (b(12, 12) << 5 | b(6, 4) << 2 | b(3, 2) << 6) as i64),
        (2, 3) if rd != 0 => (load(8), rd, 2, 0, (b(12, 12) << 5 | b(6, 5) << 3 | b(4, 2) << 6) as i64),
        (2, 4) => match (b(12, 12), rd, rs2) {
            (0, _, 1..) => (Op::Alu(Add), rd, 0, rs2, 0),
            (0, 1.., 0) => (Op::Jalr, 0, rd, 0, 0),
            (1, _, 1..) => (Op::Alu(Add), rd, rd, rs2, 0),
            (1, 1.., 0) => (Op::Jalr, 1, rd, 0, 0),
            _ => return None,
        },
        (2, 6) => (store(4), 0, 2, rs2, (b(12, 9) << 2 | b(8, 7) << 6) as i64),
        (2, 7) => (store(8), 0, 2, rs2, (b(12, 10) << 3 | b(9, 7) << 6) as i64),
        _ => return None,
    };
    Some(Instruction { op, rd: rd as usize, rs1: rs1 as usize, rs2: rs2 as usize, imm, length: 2 })
}
