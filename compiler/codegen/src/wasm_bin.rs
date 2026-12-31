//! Zero-dependency WebAssembly 1.0 binary encoder (VELO-ADR-001, VELO-ADR-002).
//!
//! Emits spec-compliant `.wasm` modules verified by Wasmtime.

/// WebAssembly value types.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ValType {
    I32 = 0x7F,
    I64 = 0x7E,
    F32 = 0x7D,
    F64 = 0x7C,
}

/// WebAssembly block result type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockType {
    Empty,
    Val(ValType),
}

impl BlockType {
    fn encode(self, out: &mut Vec<u8>) {
        match self {
            Self::Empty => out.push(0x40),
            Self::Val(v) => out.push(v as u8),
        }
    }
}

/// Function type signature `(params) -> (results)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FuncType {
    pub params: Vec<ValType>,
    pub results: Vec<ValType>,
}

/// Function body builder with typed instruction emission.
#[derive(Debug, Default, Clone)]
pub struct FuncBody {
    locals: Vec<ValType>,
    code: Vec<u8>,
}

impl FuncBody {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_local(&mut self, ty: ValType) -> u32 {
        let idx = self.locals.len() as u32;
        self.locals.push(ty);
        idx
    }

    pub fn unreachable(&mut self) {
        self.code.push(0x00);
    }

    pub fn nop(&mut self) {
        self.code.push(0x01);
    }

    pub fn block(&mut self, bt: BlockType) {
        self.code.push(0x02);
        bt.encode(&mut self.code);
    }

    pub fn loop_(&mut self, bt: BlockType) {
        self.code.push(0x03);
        bt.encode(&mut self.code);
    }

    pub fn if_(&mut self, bt: BlockType) {
        self.code.push(0x04);
        bt.encode(&mut self.code);
    }

    pub fn else_(&mut self) {
        self.code.push(0x05);
    }

    pub fn end(&mut self) {
        self.code.push(0x0B);
    }

    pub fn br(&mut self, depth: u32) {
        self.code.push(0x0C);
        encode_u32(depth, &mut self.code);
    }

    pub fn br_if(&mut self, depth: u32) {
        self.code.push(0x0D);
        encode_u32(depth, &mut self.code);
    }

    pub fn br_table(&mut self, targets: &[u32], default: u32) {
        self.code.push(0x0E);
        encode_u32(targets.len() as u32, &mut self.code);
        for &t in targets {
            encode_u32(t, &mut self.code);
        }
        encode_u32(default, &mut self.code);
    }

    pub fn return_(&mut self) {
        self.code.push(0x0F);
    }

    pub fn call(&mut self, func_idx: u32) {
        self.code.push(0x10);
        encode_u32(func_idx, &mut self.code);
    }

    pub fn call_indirect(&mut self, type_idx: u32) {
        self.code.push(0x11);
        encode_u32(type_idx, &mut self.code);
        self.code.push(0x00); // table 0
    }

    pub fn drop_(&mut self) {
        self.code.push(0x1A);
    }

    pub fn select(&mut self) {
        self.code.push(0x1B);
    }

    pub fn local_get(&mut self, idx: u32) {
        self.code.push(0x20);
        encode_u32(idx, &mut self.code);
    }

    pub fn local_set(&mut self, idx: u32) {
        self.code.push(0x21);
        encode_u32(idx, &mut self.code);
    }

    pub fn local_tee(&mut self, idx: u32) {
        self.code.push(0x22);
        encode_u32(idx, &mut self.code);
    }

    pub fn global_get(&mut self, idx: u32) {
        self.code.push(0x23);
        encode_u32(idx, &mut self.code);
    }

    pub fn global_set(&mut self, idx: u32) {
        self.code.push(0x24);
        encode_u32(idx, &mut self.code);
    }

    pub fn i32_load(&mut self, align: u32, offset: u32) {
        self.code.push(0x28);
        encode_u32(align, &mut self.code);
        encode_u32(offset, &mut self.code);
    }

    pub fn i64_load(&mut self, align: u32, offset: u32) {
        self.code.push(0x29);
        encode_u32(align, &mut self.code);
        encode_u32(offset, &mut self.code);
    }

    pub fn f64_load(&mut self, align: u32, offset: u32) {
        self.code.push(0x2B);
        encode_u32(align, &mut self.code);
        encode_u32(offset, &mut self.code);
    }

    pub fn i32_load8_u(&mut self, align: u32, offset: u32) {
        self.code.push(0x2D);
        encode_u32(align, &mut self.code);
        encode_u32(offset, &mut self.code);
    }

    pub fn i64_load8_s(&mut self, align: u32, offset: u32) {
        self.code.push(0x30);
        encode_u32(align, &mut self.code);
        encode_u32(offset, &mut self.code);
    }

    pub fn i64_load8_u(&mut self, align: u32, offset: u32) {
        self.code.push(0x31);
        encode_u32(align, &mut self.code);
        encode_u32(offset, &mut self.code);
    }

    pub fn i64_load16_s(&mut self, align: u32, offset: u32) {
        self.code.push(0x32);
        encode_u32(align, &mut self.code);
        encode_u32(offset, &mut self.code);
    }

    pub fn i64_load16_u(&mut self, align: u32, offset: u32) {
        self.code.push(0x33);
        encode_u32(align, &mut self.code);
        encode_u32(offset, &mut self.code);
    }

    pub fn i64_load32_s(&mut self, align: u32, offset: u32) {
        self.code.push(0x34);
        encode_u32(align, &mut self.code);
        encode_u32(offset, &mut self.code);
    }

    pub fn i64_load32_u(&mut self, align: u32, offset: u32) {
        self.code.push(0x35);
        encode_u32(align, &mut self.code);
        encode_u32(offset, &mut self.code);
    }

    pub fn i32_store(&mut self, align: u32, offset: u32) {
        self.code.push(0x36);
        encode_u32(align, &mut self.code);
        encode_u32(offset, &mut self.code);
    }

    pub fn i64_store(&mut self, align: u32, offset: u32) {
        self.code.push(0x37);
        encode_u32(align, &mut self.code);
        encode_u32(offset, &mut self.code);
    }

    pub fn f64_store(&mut self, align: u32, offset: u32) {
        self.code.push(0x39);
        encode_u32(align, &mut self.code);
        encode_u32(offset, &mut self.code);
    }

    pub fn i32_store8(&mut self, align: u32, offset: u32) {
        self.code.push(0x3A);
        encode_u32(align, &mut self.code);
        encode_u32(offset, &mut self.code);
    }

    pub fn i64_store8(&mut self, align: u32, offset: u32) {
        self.code.push(0x3C);
        encode_u32(align, &mut self.code);
        encode_u32(offset, &mut self.code);
    }

    pub fn i64_store16(&mut self, align: u32, offset: u32) {
        self.code.push(0x3D);
        encode_u32(align, &mut self.code);
        encode_u32(offset, &mut self.code);
    }

    pub fn i64_store32(&mut self, align: u32, offset: u32) {
        self.code.push(0x3E);
        encode_u32(align, &mut self.code);
        encode_u32(offset, &mut self.code);
    }

    pub fn memory_size(&mut self) {
        self.code.push(0x3F);
        self.code.push(0x00);
    }

    pub fn memory_grow(&mut self) {
        self.code.push(0x40);
        self.code.push(0x00);
    }

    pub fn i32_const(&mut self, v: i32) {
        self.code.push(0x41);
        encode_i32(v, &mut self.code);
    }

    pub fn i64_const(&mut self, v: i64) {
        self.code.push(0x42);
        encode_i64(v, &mut self.code);
    }

    pub fn f64_const(&mut self, bits: u64) {
        self.code.push(0x44);
        self.code.extend_from_slice(&bits.to_le_bytes());
    }

    // i32 comparisons
    pub fn i32_eqz(&mut self) { self.code.push(0x45); }
    pub fn i32_eq(&mut self) { self.code.push(0x46); }
    pub fn i32_ne(&mut self) { self.code.push(0x47); }
    pub fn i32_lt_s(&mut self) { self.code.push(0x48); }
    pub fn i32_lt_u(&mut self) { self.code.push(0x49); }
    pub fn i32_gt_s(&mut self) { self.code.push(0x4A); }
    pub fn i32_gt_u(&mut self) { self.code.push(0x4B); }
    pub fn i32_le_s(&mut self) { self.code.push(0x4C); }
    pub fn i32_le_u(&mut self) { self.code.push(0x4D); }
    pub fn i32_ge_s(&mut self) { self.code.push(0x4E); }
    pub fn i32_ge_u(&mut self) { self.code.push(0x4F); }

    // i64 comparisons
    pub fn i64_eqz(&mut self) { self.code.push(0x50); }
    pub fn i64_eq(&mut self) { self.code.push(0x51); }
    pub fn i64_ne(&mut self) { self.code.push(0x52); }
    pub fn i64_lt_s(&mut self) { self.code.push(0x53); }
    pub fn i64_lt_u(&mut self) { self.code.push(0x54); }
    pub fn i64_gt_s(&mut self) { self.code.push(0x55); }
    pub fn i64_gt_u(&mut self) { self.code.push(0x56); }
    pub fn i64_le_s(&mut self) { self.code.push(0x57); }
    pub fn i64_le_u(&mut self) { self.code.push(0x58); }
    pub fn i64_ge_s(&mut self) { self.code.push(0x59); }
    pub fn i64_ge_u(&mut self) { self.code.push(0x5A); }

    // f64 comparisons
    pub fn f64_eq(&mut self) { self.code.push(0x61); }
    pub fn f64_ne(&mut self) { self.code.push(0x62); }
    pub fn f64_lt(&mut self) { self.code.push(0x63); }
    pub fn f64_gt(&mut self) { self.code.push(0x64); }
    pub fn f64_le(&mut self) { self.code.push(0x65); }
    pub fn f64_ge(&mut self) { self.code.push(0x66); }

    // i32 arithmetic
    pub fn i32_clz(&mut self) { self.code.push(0x67); }
    pub fn i32_add(&mut self) { self.code.push(0x6A); }
    pub fn i32_sub(&mut self) { self.code.push(0x6B); }
    pub fn i32_mul(&mut self) { self.code.push(0x6C); }
    pub fn i32_div_s(&mut self) { self.code.push(0x6D); }
    pub fn i32_div_u(&mut self) { self.code.push(0x6E); }
    pub fn i32_rem_u(&mut self) { self.code.push(0x70); }
    pub fn i32_and(&mut self) { self.code.push(0x71); }
    pub fn i32_or(&mut self) { self.code.push(0x72); }
    pub fn i32_xor(&mut self) { self.code.push(0x73); }
    pub fn i32_shl(&mut self) { self.code.push(0x74); }
    pub fn i32_shr_u(&mut self) { self.code.push(0x76); }
    pub fn i32_rotl(&mut self) { self.code.push(0x77); }
    pub fn i32_rotr(&mut self) { self.code.push(0x78); }

    // i64 arithmetic
    pub fn i64_clz(&mut self) { self.code.push(0x79); }
    pub fn i64_add(&mut self) { self.code.push(0x7C); }
    pub fn i64_sub(&mut self) { self.code.push(0x7D); }
    pub fn i64_mul(&mut self) { self.code.push(0x7E); }
    pub fn i64_div_s(&mut self) { self.code.push(0x7F); }
    pub fn i64_div_u(&mut self) { self.code.push(0x80); }
    pub fn i64_rem_s(&mut self) { self.code.push(0x81); }
    pub fn i64_rem_u(&mut self) { self.code.push(0x82); }
    pub fn i64_and(&mut self) { self.code.push(0x83); }
    pub fn i64_or(&mut self) { self.code.push(0x84); }
    pub fn i64_xor(&mut self) { self.code.push(0x85); }
    pub fn i64_shl(&mut self) { self.code.push(0x86); }
    pub fn i64_shr_s(&mut self) { self.code.push(0x87); }
    pub fn i64_shr_u(&mut self) { self.code.push(0x88); }
    pub fn i64_rotl(&mut self) { self.code.push(0x89); }
    pub fn i64_rotr(&mut self) { self.code.push(0x8A); }

    // f64 arithmetic (used ONLY for explicit Float64, never Decimal!)
    pub fn f64_neg(&mut self) { self.code.push(0x9A); }
    pub fn f64_add(&mut self) { self.code.push(0xA0); }
    pub fn f64_sub(&mut self) { self.code.push(0xA1); }
    pub fn f64_mul(&mut self) { self.code.push(0xA2); }
    pub fn f64_div(&mut self) { self.code.push(0xA3); }

    // Conversions
    pub fn i32_wrap_i64(&mut self) { self.code.push(0xA7); }
    pub fn i64_extend_i32_s(&mut self) { self.code.push(0xAC); }
    pub fn i64_extend_i32_u(&mut self) { self.code.push(0xAD); }

    fn encode(&self, out: &mut Vec<u8>) {
        let mut body = Vec::new();
        // Group consecutive locals of identical ValType
        let mut groups: Vec<(u32, ValType)> = Vec::new();
        for &ty in &self.locals {
            if let Some(last) = groups.last_mut()
                && last.1 == ty
            {
                last.0 += 1;
            } else {
                groups.push((1, ty));
            }
        }
        encode_u32(groups.len() as u32, &mut body);
        for (count, ty) in groups {
            encode_u32(count, &mut body);
            body.push(ty as u8);
        }
        body.extend_from_slice(&self.code);
        body.push(0x0B); // function end
        encode_u32(body.len() as u32, out);
        out.extend_from_slice(&body);
    }
}

/// Complete WebAssembly 1.0 module builder.
#[derive(Debug, Default)]
pub struct WasmModule {
    types: Vec<FuncType>,
    imports: Vec<(String, String, u32)>,
    func_type_indices: Vec<u32>,
    func_bodies: Vec<FuncBody>,
    table_funcs: Vec<u32>,
    uses_indirect_table: bool,
    memory_min_pages: u32,
    globals: Vec<(ValType, bool, i32)>,
    exports: Vec<(String, u8, u32)>,
    data_segments: Vec<(u32, Vec<u8>)>,
}

impl WasmModule {
    pub fn new(memory_min_pages: u32) -> Self {
        Self {
            memory_min_pages,
            ..Self::default()
        }
    }

    pub fn intern_type(&mut self, params: Vec<ValType>, results: Vec<ValType>) -> u32 {
        let ft = FuncType { params, results };
        if let Some(pos) = self.types.iter().position(|t| t == &ft) {
            return pos as u32;
        }
        let idx = self.types.len() as u32;
        self.types.push(ft);
        idx
    }

    pub fn add_import_func(
        &mut self,
        module: &str,
        name: &str,
        params: Vec<ValType>,
        results: Vec<ValType>,
    ) -> u32 {
        let type_idx = self.intern_type(params, results);
        let func_idx = self.imports.len() as u32;
        self.imports.push((module.to_string(), name.to_string(), type_idx));
        func_idx
    }

    /// Reserves a defined function index (must be called after all imports are registered).
    pub fn reserve_func(&mut self, params: Vec<ValType>, results: Vec<ValType>) -> u32 {
        let type_idx = self.intern_type(params, results);
        let func_idx = (self.imports.len() + self.func_type_indices.len()) as u32;
        self.func_type_indices.push(type_idx);
        self.func_bodies.push(FuncBody::new());
        func_idx
    }

    pub fn set_func_body(&mut self, func_idx: u32, body: FuncBody) {
        let def_idx = (func_idx as usize) - self.imports.len();
        self.func_bodies[def_idx] = body;
    }

    /// Registers a function in table 0 for `call_indirect`, returning its slot index.
    pub fn add_table_func(&mut self, func_idx: u32) -> u32 {
        if let Some(pos) = self.table_funcs.iter().position(|&f| f == func_idx) {
            return pos as u32;
        }
        let slot = self.table_funcs.len() as u32;
        self.table_funcs.push(func_idx);
        slot
    }

    /// Ensures funcref table 0 is emitted even when `call_indirect` appears with 0 table entries.
    pub fn require_indirect_table(&mut self) {
        self.uses_indirect_table = true;
    }

    pub fn add_global_i32(&mut self, mutable: bool, init: i32) -> u32 {
        let idx = self.globals.len() as u32;
        self.globals.push((ValType::I32, mutable, init));
        idx
    }

    pub fn export_func(&mut self, name: &str, func_idx: u32) {
        self.exports.push((name.to_string(), 0x00, func_idx));
    }

    pub fn export_memory(&mut self, name: &str, mem_idx: u32) {
        self.exports.push((name.to_string(), 0x02, mem_idx));
    }

    pub fn add_data(&mut self, offset: u32, bytes: Vec<u8>) {
        self.data_segments.push((offset, bytes));
    }

    /// Encodes the complete `.wasm` binary.
    pub fn finish(&self) -> Vec<u8> {
        let mut out = Vec::new();
        // Magic + Version 1
        out.extend_from_slice(&[0x00, 0x61, 0x73, 0x6D, 0x01, 0x00, 0x00, 0x00]);

        // Section 1: Type
        if !self.types.is_empty() {
            let mut sec = Vec::new();
            encode_u32(self.types.len() as u32, &mut sec);
            for ft in &self.types {
                sec.push(0x60);
                encode_u32(ft.params.len() as u32, &mut sec);
                for &p in &ft.params {
                    sec.push(p as u8);
                }
                encode_u32(ft.results.len() as u32, &mut sec);
                for &r in &ft.results {
                    sec.push(r as u8);
                }
            }
            emit_section(1, &sec, &mut out);
        }

        // Section 2: Import
        if !self.imports.is_empty() {
            let mut sec = Vec::new();
            encode_u32(self.imports.len() as u32, &mut sec);
            for (m, n, ty_idx) in &self.imports {
                encode_str(m, &mut sec);
                encode_str(n, &mut sec);
                sec.push(0x00); // func import
                encode_u32(*ty_idx, &mut sec);
            }
            emit_section(2, &sec, &mut out);
        }

        // Section 3: Function
        if !self.func_type_indices.is_empty() {
            let mut sec = Vec::new();
            encode_u32(self.func_type_indices.len() as u32, &mut sec);
            for &ty_idx in &self.func_type_indices {
                encode_u32(ty_idx, &mut sec);
            }
            emit_section(3, &sec, &mut out);
        }

        // Section 4: Table (funcref table 0 for first-class functions & closures)
        if !self.table_funcs.is_empty() || self.uses_indirect_table {
            let mut sec = Vec::new();
            encode_u32(1, &mut sec);
            sec.push(0x70); // funcref
            sec.push(0x01); // min and max limits
            let len = self.table_funcs.len() as u32;
            encode_u32(len, &mut sec);
            encode_u32(len, &mut sec);
            emit_section(4, &sec, &mut out);
        }

        // Section 5: Memory
        {
            let mut sec = Vec::new();
            encode_u32(1, &mut sec);
            sec.push(0x00); // min only
            encode_u32(self.memory_min_pages, &mut sec);
            emit_section(5, &sec, &mut out);
        }

        // Section 6: Global
        if !self.globals.is_empty() {
            let mut sec = Vec::new();
            encode_u32(self.globals.len() as u32, &mut sec);
            for &(ty, mutable, init) in &self.globals {
                sec.push(ty as u8);
                sec.push(if mutable { 0x01 } else { 0x00 });
                sec.push(0x41); // i32.const
                encode_i32(init, &mut sec);
                sec.push(0x0B); // end
            }
            emit_section(6, &sec, &mut out);
        }

        // Section 7: Export
        if !self.exports.is_empty() {
            let mut sec = Vec::new();
            encode_u32(self.exports.len() as u32, &mut sec);
            for (name, kind, idx) in &self.exports {
                encode_str(name, &mut sec);
                sec.push(*kind);
                encode_u32(*idx, &mut sec);
            }
            emit_section(7, &sec, &mut out);
        }

        // Section 9: Element (populates funcref table 0 from offset 0)
        if !self.table_funcs.is_empty() {
            let mut sec = Vec::new();
            encode_u32(1, &mut sec);
            sec.push(0x00); // active segment, table 0
            sec.push(0x41); // i32.const 0
            encode_i32(0, &mut sec);
            sec.push(0x0B); // end
            encode_u32(self.table_funcs.len() as u32, &mut sec);
            for &fidx in &self.table_funcs {
                encode_u32(fidx, &mut sec);
            }
            emit_section(9, &sec, &mut out);
        }

        // Section 10: Code
        if !self.func_bodies.is_empty() {
            let mut sec = Vec::new();
            encode_u32(self.func_bodies.len() as u32, &mut sec);
            for body in &self.func_bodies {
                body.encode(&mut sec);
            }
            emit_section(10, &sec, &mut out);
        }

        // Section 11: Data
        if !self.data_segments.is_empty() {
            let mut sec = Vec::new();
            encode_u32(self.data_segments.len() as u32, &mut sec);
            for (offset, bytes) in &self.data_segments {
                sec.push(0x00); // active memory 0
                sec.push(0x41); // i32.const
                encode_i32(*offset as i32, &mut sec);
                sec.push(0x0B); // end
                encode_u32(bytes.len() as u32, &mut sec);
                sec.extend_from_slice(bytes);
            }
            emit_section(11, &sec, &mut out);
        }

        out
    }
}

fn emit_section(id: u8, payload: &[u8], out: &mut Vec<u8>) {
    out.push(id);
    encode_u32(payload.len() as u32, out);
    out.extend_from_slice(payload);
}

fn encode_str(s: &str, out: &mut Vec<u8>) {
    encode_u32(s.len() as u32, out);
    out.extend_from_slice(s.as_bytes());
}

fn encode_u32(mut v: u32, out: &mut Vec<u8>) {
    loop {
        let mut byte = (v & 0x7F) as u8;
        v >>= 7;
        if v != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if v == 0 {
            break;
        }
    }
}

fn encode_i32(mut v: i32, out: &mut Vec<u8>) {
    loop {
        let byte = (v & 0x7F) as u8;
        v >>= 7;
        let done = (v == 0 && (byte & 0x40) == 0) || (v == -1 && (byte & 0x40) != 0);
        if done {
            out.push(byte);
            break;
        }
        out.push(byte | 0x80);
    }
}

fn encode_i64(mut v: i64, out: &mut Vec<u8>) {
    loop {
        let byte = (v & 0x7F) as u8;
        v >>= 7;
        let done = (v == 0 && (byte & 0x40) == 0) || (v == -1 && (byte & 0x40) != 0);
        if done {
            out.push(byte);
            break;
        }
        out.push(byte | 0x80);
    }
}
