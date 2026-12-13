//! Port of `btools.expressions`: lookups.dat metadata, the profile language parser
//! (`BExpression`) and the evaluation contexts for ways and nodes, including the
//! result cache of the way context.

use crate::util::{BitReader, java_float_to_string, parse_java_float};
use std::collections::HashMap;
use std::rc::Rc;

const OR_EXP: u8 = 10;
const AND_EXP: u8 = 11;
const NOT_EXP: u8 = 12;
const ADD_EXP: u8 = 20;
const MULTIPLY_EXP: u8 = 21;
const DIVIDE_EXP: u8 = 22;
const MAX_EXP: u8 = 23;
const EQUAL_EXP: u8 = 24;
const GREATER_EXP: u8 = 25;
const MIN_EXP: u8 = 26;
const SUB_EXP: u8 = 27;
const LESSER_EXP: u8 = 28;
const XOR_EXP: u8 = 29;
const SWITCH_EXP: u8 = 30;
const ASSIGN_EXP: u8 = 31;
const LOOKUP_EXP: u8 = 32;
const NUMBER_EXP: u8 = 33;
const VARIABLE_EXP: u8 = 34;
const FOREIGN_VARIABLE_EXP: u8 = 35;
const VARIABLE_GET_EXP: u8 = 36;

const NONE: u32 = u32::MAX;
/// Way result cache: two generations of this size (Java: LruMap of 32768 entries).
const CACHE_GENERATION_SIZE: usize = 16384;
const VAR_CACHE_SIZE: usize = 4096;

#[derive(Clone, Copy)]
struct Expr {
    typ: u8,
    op1: u32,
    op2: u32,
    op3: u32,
    number_value: f32,
    variable_idx: i32,
    lookup_name_idx: i32,
    lv_start: u32,
    lv_len: u32,
    do_not_change: bool,
}

impl Expr {
    fn new(typ: u8) -> Self {
        Expr {
            typ,
            op1: NONE,
            op2: NONE,
            op3: NONE,
            number_value: 0.0,
            variable_idx: 0,
            lookup_name_idx: -1,
            lv_start: 0,
            lv_len: 0,
            do_not_change: false,
        }
    }
}

struct LookupValue {
    value: String,
    aliases: Vec<String>,
}

impl LookupValue {
    fn new(v: &str) -> Self {
        LookupValue { value: v.to_string(), aliases: Vec::new() }
    }
    fn matches(&self, s: &str) -> bool {
        self.value == s || self.aliases.iter().any(|a| a == s)
    }
}

/// Error raised while parsing lookups or profiles (Java: IllegalArgumentException).
pub type ParseResult<T> = Result<T, String>;

struct Tokenizer {
    chars: Vec<char>,
    pos: usize,
    reader_done: bool,
}

/// One evaluation context (`BExpressionContext` + Way/Node subclass).
pub struct ExprContext {
    context: String,
    is_way: bool,
    in_our_context: bool,
    pub model_class: Option<String>,
    lookup_numbers: HashMap<String, usize>,
    lookup_values: Vec<Vec<LookupValue>>,
    lookup_names: Vec<String>,
    lookup_idx_used: Vec<bool>,
    lookup_data: Vec<i32>,
    parsed_lines: usize,
    fix_tags_written: bool,
    variable_numbers: HashMap<String, usize>,
    last_assigned: Vec<u32>,
    exprs: Vec<Expr>,
    lv_pool: Vec<i32>,
    expression_list: Vec<u32>,
    variable_data: Vec<f32>,
    min_write_idx: usize,
    build_in_idx: Vec<i32>,
    n_build_in: usize,
    current_vars: Rc<[f32]>,
    current_offset: usize,
    cache: Option<crate::util::FxHashMap<Box<[u8]>, Rc<[f32]>>>,
    /// previous generation of the cache (a cheap LRU approximation, like Java's LruMap)
    cache_old: crate::util::FxHashMap<Box<[u8]>, Rc<[f32]>>,
    /// unifies identical result arrays (Java's resultVarCache)
    var_cache: crate::util::FxHashMap<Box<[u32]>, Rc<[f32]>>,
    no_start_ways: Vec<i32>,
    decode_forbidden: bool,
    tok: Option<Tokenizer>,
}

const WAY_VARS: [&str; 20] = [
    "costfactor",
    "turncost",
    "uphillcostfactor",
    "downhillcostfactor",
    "initialcost",
    "nodeaccessgranted",
    "initialclassifier",
    "trafficsourcedensity",
    "istrafficbackbone",
    "priorityclassifier",
    "classifiermask",
    "maxspeed",
    "uphillcost",
    "downhillcost",
    "uphillcutoff",
    "downhillcutoff",
    "uphillmaxslope",
    "downhillmaxslope",
    "uphillmaxslopecost",
    "downhillmaxslopecost",
];
const NODE_VARS: [&str; 1] = ["initialcost"];

/// Version info from lookups.dat.
#[derive(Default, Clone, Copy)]
pub struct LookupMeta {
    pub lookup_version: i16,
    pub lookup_minor_version: i16,
}

/// Reads lookups.dat into the way and node contexts (`BExpressionMetaData.readMetaData`).
pub fn read_meta_data(text: &str, way: &mut ExprContext, node: &mut ExprContext) -> ParseResult<LookupMeta> {
    let mut meta = LookupMeta { lookup_version: -1, lookup_minor_version: -1 };
    #[derive(PartialEq)]
    enum Cur {
        None,
        Way,
        Node,
    }
    let mut cur = Cur::None;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(c) = line.strip_prefix("---context:") {
            cur = match c {
                "way" => Cur::Way,
                "node" => Cur::Node,
                _ => Cur::None,
            };
            continue;
        }
        if let Some(v) = line.strip_prefix("---lookupversion:") {
            meta.lookup_version = v.trim().parse().map_err(|_| format!("bad lookupversion {v}"))?;
            continue;
        }
        if let Some(v) = line.strip_prefix("---minorversion:") {
            meta.lookup_minor_version = v.trim().parse().map_err(|_| format!("bad minorversion {v}"))?;
            continue;
        }
        if line.starts_with("---minappversion:") || line.starts_with("---readvarlength") {
            continue;
        }
        match cur {
            Cur::Way => way.parse_meta_line(line)?,
            Cur::Node => node.parse_meta_line(line)?,
            Cur::None => {}
        }
    }
    way.finish_meta_parsing()?;
    node.finish_meta_parsing()?;
    Ok(meta)
}

impl ExprContext {
    /// `hash_size` > 0 enables the result cache (the way context uses it, the node context not).
    pub fn new(is_way: bool, hash_size: usize) -> Self {
        ExprContext {
            context: if is_way { "way" } else { "node" }.to_string(),
            is_way,
            in_our_context: false,
            model_class: None,
            lookup_numbers: HashMap::new(),
            lookup_values: Vec::new(),
            lookup_names: Vec::new(),
            lookup_idx_used: Vec::new(),
            lookup_data: Vec::new(),
            parsed_lines: 0,
            fix_tags_written: false,
            variable_numbers: HashMap::new(),
            last_assigned: Vec::new(),
            exprs: Vec::new(),
            lv_pool: Vec::new(),
            expression_list: Vec::new(),
            variable_data: Vec::new(),
            min_write_idx: 0,
            build_in_idx: Vec::new(),
            n_build_in: 0,
            current_vars: Rc::from(Vec::new()),
            current_offset: 0,
            cache: if hash_size > 0 { Some(Default::default()) } else { None },
            cache_old: Default::default(),
            var_cache: Default::default(),
            no_start_ways: Vec::new(),
            decode_forbidden: true,
            tok: None,
        }
    }

    // ------------------------------------------------------------ lookups

    fn parse_meta_line(&mut self, line: &str) -> ParseResult<()> {
        self.parsed_lines += 1;
        let mut tk = line.split(' ').filter(|s| !s.is_empty());
        let name = tk.next().ok_or("empty lookup line")?;
        let value = tk.next().ok_or_else(|| format!("lookup line without value: {line}"))?;
        let name = match name.find(';') {
            Some(i) => &name[..i],
            None => name,
        };
        if !self.fix_tags_written {
            self.fix_tags_written = true;
            if self.is_way {
                self.add_lookup_value_internal("reversedirection", "yes");
            } else {
                self.add_lookup_value_internal("nodeaccessgranted", "yes");
            }
        }
        if name == "reversedirection" || name == "nodeaccessgranted" {
            return Ok(());
        }
        if let Some((num, i)) = self.add_lookup_value_internal(name, value) {
            for alias in tk {
                self.lookup_values[num][i].aliases.push(alias.to_string());
            }
        }
        Ok(())
    }

    /// `addLookupValue(name, value, null)`: returns the newly created value (name index, value index).
    fn add_lookup_value_internal(&mut self, name: &str, value: &str) -> Option<(usize, usize)> {
        let num = match self.lookup_numbers.get(name) {
            Some(&n) => n,
            None => {
                let n = self.lookup_values.len();
                self.lookup_numbers.insert(name.to_string(), n);
                self.lookup_names.push(name.to_string());
                self.lookup_values.push(vec![LookupValue::new(""), LookupValue::new("unknown")]);
                self.lookup_data.push(0);
                n
            }
        };
        let values = &mut self.lookup_values[num];
        let mut i = 0;
        while i < values.len() {
            if values[i].matches(value) {
                break;
            }
            i += 1;
        }
        let mut new_value = None;
        if i == values.len() {
            if i == 500 {
                return None;
            }
            values.push(LookupValue::new(value));
            new_value = Some((num, i));
        }
        self.lookup_data[num] = i as i32;
        new_value
    }

    fn finish_meta_parsing(&mut self) -> ParseResult<()> {
        if self.parsed_lines == 0 {
            return Err(format!("lookup table does not contain data for context {} (old version?)", self.context));
        }
        self.lookup_idx_used = vec![false; self.lookup_values.len()];
        Ok(())
    }

    pub fn is_lookup_idx_used(&self, idx: i32) -> bool {
        idx >= 0 && (idx as usize) < self.lookup_idx_used.len() && self.lookup_idx_used[idx as usize]
    }

    pub fn set_all_tags_used(&mut self) {
        for u in self.lookup_idx_used.iter_mut() {
            *u = true;
        }
    }

    fn get_lookup_name_idx(&self, name: &str) -> i32 {
        self.lookup_numbers.get(name).map(|&n| n as i32).unwrap_or(-1)
    }

    fn get_lookup_value_idx(&self, name_idx: usize, value: &str) -> i32 {
        self.lookup_values[name_idx].iter().position(|v| v.value == value).map(|i| i as i32).unwrap_or(-1)
    }

    // ------------------------------------------------------------ decoding

    /// `decode(int[] ld, boolean inverseDirection, byte[] ab)`
    fn decode_into(lookup_values: &[Vec<LookupValue>], ld: &mut [i32], inverse: bool, ab: &[u8]) {
        let mut ctx = BitReader::new(ab);
        ld[0] = if inverse { 2 } else { 0 };
        let mut inum: usize = 1;
        loop {
            let mut delta = ctx.decode_var_bits();
            if delta == 0 {
                break;
            }
            if inum as i64 + delta as i64 > ld.len() as i64 {
                break;
            }
            while delta > 1 {
                ld[inum] = 0;
                inum += 1;
                delta -= 1;
            }
            let dd = ctx.decode_var_bits();
            let mut d = if dd == 7 {
                1
            } else if dd < 7 {
                dd + 2
            } else {
                dd + 1
            };
            if d as usize >= lookup_values[inum].len() && d < 1000 {
                d = 1;
            }
            ld[inum] = d;
            inum += 1;
        }
        while inum < ld.len() {
            ld[inum] = 0;
            inum += 1;
        }
    }

    fn decode(&mut self, inverse: bool, ab: &[u8]) {
        let mut ld = std::mem::take(&mut self.lookup_data);
        Self::decode_into(&self.lookup_values, &mut ld, inverse, ab);
        self.lookup_data = ld;
    }

    /// `getKeyValueDescription`: "highway=primary maxspeed=50 ..."
    pub fn get_key_value_description(&mut self, inverse: bool, ab: &[u8]) -> String {
        self.decode(inverse, ab);
        let mut sb = String::with_capacity(200);
        for inum in 0..self.lookup_values.len() {
            let val = self.lookup_data[inum];
            let value = if val >= 1000 {
                java_float_to_string((val - 1000) as f32 / 100f32)
            } else {
                self.lookup_values[inum][val as usize].value.clone()
            };
            if !value.is_empty() {
                if !sb.is_empty() {
                    sb.push(' ');
                }
                sb.push_str(&self.lookup_names[inum]);
                sb.push('=');
                sb.push_str(&value);
            }
        }
        sb
    }

    fn get_lookup_value(&self, key: i32) -> f32 {
        if key < 0 {
            // Java would throw on a negative index; treat an unknown lookup as "not set"
            return f32::NAN;
        }
        let val = self.lookup_data[key as usize];
        if val == 0 {
            return f32::NAN;
        }
        if val < 900 {
            parse_java_float(&self.lookup_values[key as usize][val as usize].value).unwrap_or(0.0)
        } else {
            (val - 1000) as f32 / 100f32
        }
    }

    // ------------------------------------------------------------ evaluation

    fn evaluate_list(&mut self, foreign: Option<&ExprContext>) {
        for i in 0..self.expression_list.len() {
            let e = self.expression_list[i];
            self.eval(e, foreign);
        }
    }

    fn evaluate_into(&mut self, vars: &mut [f32], offset: usize, foreign: Option<&ExprContext>) {
        self.evaluate_list(foreign);
        for vi in 0..self.n_build_in {
            let idx = self.build_in_idx[vi];
            vars[vi + offset] = if idx == -1 { 0.0 } else { self.variable_data[idx as usize] };
        }
    }

    /// `evaluate(boolean inverseDirection, byte[] ab)`
    pub fn evaluate(&mut self, inverse: bool, ab: &[u8], foreign: Option<&ExprContext>) {
        if self.cache.is_none() {
            self.decode(inverse, ab);
            let mut vars = vec![0f32; self.n_build_in];
            self.evaluate_into(&mut vars, 0, foreign);
            self.current_vars = Rc::from(vars);
            self.current_offset = 0;
            return;
        }
        let mut hit = self.cache.as_ref().unwrap().get(ab).cloned();
        if hit.is_none()
            && let Some((k, v)) = self.cache_old.remove_entry(ab)
        {
            self.cache.as_mut().unwrap().insert(k, v.clone());
            hit = Some(v);
        }
        let vars = match hit {
            Some(v) => v,
            None => {
                let n = self.n_build_in;
                let mut vars = vec![0f32; 2 * n];
                self.decode(false, ab);
                self.evaluate_into(&mut vars, 0, foreign);
                self.lookup_data[0] = 2;
                self.evaluate_into(&mut vars, n, foreign);
                let bits: Box<[u32]> = vars.iter().map(|f| f.to_bits()).collect();
                let rc: Rc<[f32]> = match self.var_cache.get(&bits) {
                    Some(r) => r.clone(),
                    None => {
                        if self.var_cache.len() >= VAR_CACHE_SIZE {
                            self.var_cache.clear();
                        }
                        let r: Rc<[f32]> = Rc::from(vars);
                        self.var_cache.insert(bits, r.clone());
                        r
                    }
                };
                let cache = self.cache.as_mut().unwrap();
                cache.insert(Box::from(ab), rc.clone());
                if cache.len() >= CACHE_GENERATION_SIZE {
                    self.cache_old = std::mem::take(cache);
                }
                rc
            }
        };
        self.current_vars = vars;
        self.current_offset = if inverse { self.n_build_in } else { 0 };
    }

    #[inline]
    pub fn get_build_in_variable(&self, idx: usize) -> f32 {
        self.current_vars[idx + self.current_offset]
    }

    fn set_inverse_vars(&mut self) {
        self.current_offset = self.n_build_in;
    }

    pub fn get_variable_value(&self, name: &str, default: f32) -> f32 {
        match self.variable_numbers.get(name) {
            Some(&n) => self.variable_data[n],
            None => default,
        }
    }

    /// `getOutputVariableIndex`
    pub fn get_output_variable_index(&mut self, name: &str, must_exist: bool) -> ParseResult<usize> {
        let idx = self.get_variable_idx(name, false);
        if idx < 0 {
            if must_exist {
                return Err(format!("unknown variable: {name}"));
            }
        } else if (idx as usize) < self.min_write_idx {
            return Err(format!("bad access to global variable: {name}"));
        }
        for i in 0..self.n_build_in {
            if self.build_in_idx[i] == idx {
                return Ok(i);
            }
        }
        self.build_in_idx.push(idx);
        self.n_build_in += 1;
        Ok(self.n_build_in - 1)
    }

    fn get_variable_idx(&mut self, name: &str, create: bool) -> i32 {
        match self.variable_numbers.get(name) {
            Some(&n) => n as i32,
            None => {
                if create {
                    let n = self.variable_numbers.len();
                    self.variable_numbers.insert(name.to_string(), n);
                    self.last_assigned.push(NONE);
                    n as i32
                } else {
                    -1
                }
            }
        }
    }

    fn eval(&mut self, id: u32, foreign: Option<&ExprContext>) -> f32 {
        let e = self.exprs[id as usize];
        match e.typ {
            OR_EXP => {
                if self.eval(e.op1, foreign) != 0.0 || self.eval(e.op2, foreign) != 0.0 { 1.0 } else { 0.0 }
            }
            XOR_EXP => {
                let a = self.eval(e.op1, foreign) != 0.0;
                let b = self.eval(e.op2, foreign) != 0.0;
                if a ^ b { 1.0 } else { 0.0 }
            }
            AND_EXP => {
                if self.eval(e.op1, foreign) != 0.0 && self.eval(e.op2, foreign) != 0.0 { 1.0 } else { 0.0 }
            }
            ADD_EXP => self.eval(e.op1, foreign) + self.eval(e.op2, foreign),
            SUB_EXP => self.eval(e.op1, foreign) - self.eval(e.op2, foreign),
            MULTIPLY_EXP => self.eval(e.op1, foreign) * self.eval(e.op2, foreign),
            DIVIDE_EXP => {
                let a = self.eval(e.op1, foreign);
                let b = self.eval(e.op2, foreign);
                // Java throws "div by zero"; profiles never divide by zero at runtime
                if b == 0.0 { f32::INFINITY } else { a / b }
            }
            MAX_EXP => {
                let a = self.eval(e.op1, foreign);
                let b = self.eval(e.op2, foreign);
                if a > b { a } else { b }
            }
            MIN_EXP => {
                let a = self.eval(e.op1, foreign);
                let b = self.eval(e.op2, foreign);
                if a < b { a } else { b }
            }
            EQUAL_EXP => {
                if self.eval(e.op1, foreign) == self.eval(e.op2, foreign) { 1.0 } else { 0.0 }
            }
            GREATER_EXP => {
                if self.eval(e.op1, foreign) > self.eval(e.op2, foreign) { 1.0 } else { 0.0 }
            }
            LESSER_EXP => {
                if self.eval(e.op1, foreign) < self.eval(e.op2, foreign) { 1.0 } else { 0.0 }
            }
            SWITCH_EXP => {
                if self.eval(e.op1, foreign) != 0.0 { self.eval(e.op2, foreign) } else { self.eval(e.op3, foreign) }
            }
            ASSIGN_EXP => {
                let v = self.eval(e.op1, foreign);
                self.variable_data[e.variable_idx as usize] = v;
                v
            }
            LOOKUP_EXP => {
                let cur = self.lookup_data[e.lookup_name_idx as usize];
                let s = e.lv_start as usize;
                if self.lv_pool[s..s + e.lv_len as usize].contains(&cur) { 1.0 } else { 0.0 }
            }
            NUMBER_EXP => e.number_value,
            VARIABLE_EXP => self.variable_data[e.variable_idx as usize],
            FOREIGN_VARIABLE_EXP => match foreign {
                Some(f) => f.get_build_in_variable(e.variable_idx as usize),
                None => 0.0,
            },
            VARIABLE_GET_EXP => self.get_lookup_value(e.lookup_name_idx),
            NOT_EXP => {
                if self.eval(e.op1, foreign) == 0.0 { 1.0 } else { 0.0 }
            }
            _ => 0.0,
        }
    }

    // ------------------------------------------------------------ way validator

    /// `BExpressionContextWay.accessType`: 0 = nothing, 1 = no matching, 2 = normal
    pub fn access_type(&mut self, description: &[u8]) -> i32 {
        self.evaluate(false, description, None);
        let mut min_cost_factor = self.get_build_in_variable(0);
        if min_cost_factor >= 9999.0 {
            self.set_inverse_vars();
            let reverse = self.get_build_in_variable(0);
            if reverse < min_cost_factor {
                min_cost_factor = reverse;
            }
        }
        if min_cost_factor < 9999.0 {
            2
        } else if self.decode_forbidden {
            if min_cost_factor < 10000.0 { 1 } else { 0 }
        } else {
            0
        }
    }

    pub fn set_decode_forbidden(&mut self, v: bool) {
        self.decode_forbidden = v;
    }

    pub fn check_start_way(&self, ab: Option<&[u8]>) -> bool {
        let Some(ab) = ab else { return true };
        if self.no_start_ways.is_empty() {
            return true;
        }
        let mut ld2 = vec![0i32; 512];
        Self::decode_into(&self.lookup_values, &mut ld2, false, ab);
        for p in self.no_start_ways.chunks(2) {
            if p.len() == 2 && p[0] >= 0 && ld2[p[0] as usize] == p[1] {
                return false;
            }
        }
        true
    }

    pub fn free_no_ways(&mut self) {
        self.no_start_ways.clear();
    }

    // ------------------------------------------------------------ way / node accessors

    pub fn get_costfactor(&self) -> f32 {
        self.get_build_in_variable(0)
    }
    pub fn get_turncost(&self) -> f32 {
        self.get_build_in_variable(1)
    }
    pub fn get_uphill_costfactor(&self) -> f32 {
        self.get_build_in_variable(2)
    }
    pub fn get_downhill_costfactor(&self) -> f32 {
        self.get_build_in_variable(3)
    }
    /// way: index 4, node: index 0
    pub fn get_initialcost(&self) -> f32 {
        self.get_build_in_variable(if self.is_way { 4 } else { 0 })
    }
    pub fn get_node_access_granted(&self) -> f32 {
        self.get_build_in_variable(5)
    }
    pub fn get_initial_classifier(&self) -> f32 {
        self.get_build_in_variable(6)
    }
    pub fn get_is_traffic_backbone(&self) -> f32 {
        self.get_build_in_variable(8)
    }
    pub fn get_priority_classifier(&self) -> f32 {
        self.get_build_in_variable(9)
    }
    pub fn get_classifier_mask(&self) -> f32 {
        self.get_build_in_variable(10)
    }
    pub fn get_maxspeed(&self) -> f32 {
        self.get_build_in_variable(11)
    }
    pub fn get_uphillcost(&self) -> f32 {
        self.get_build_in_variable(12)
    }
    pub fn get_downhillcost(&self) -> f32 {
        self.get_build_in_variable(13)
    }
    pub fn get_uphillcutoff(&self) -> f32 {
        self.get_build_in_variable(14)
    }
    pub fn get_downhillcutoff(&self) -> f32 {
        self.get_build_in_variable(15)
    }
    pub fn get_uphillmaxslope(&self) -> f32 {
        self.get_build_in_variable(16)
    }
    pub fn get_downhillmaxslope(&self) -> f32 {
        self.get_build_in_variable(17)
    }
    pub fn get_uphillmaxslopecost(&self) -> f32 {
        self.get_build_in_variable(18)
    }
    pub fn get_downhillmaxslopecost(&self) -> f32 {
        self.get_build_in_variable(19)
    }

    // ------------------------------------------------------------ profile parsing

    /// `parseFile(file, readOnlyContext, keyValues)`. `foreign` is the way context when
    /// parsing the node context (for `way:xxx` variables).
    pub fn parse_file(
        &mut self,
        text: &str,
        file_name: &str,
        read_only_context: Option<&str>,
        key_values: Option<&[(String, String)]>,
        mut foreign: Option<&mut ExprContext>,
    ) -> ParseResult<()> {
        let res = (|| -> ParseResult<()> {
            if let Some(ro) = read_only_context {
                let real = std::mem::replace(&mut self.context, ro.to_string());
                self.expression_list = self.parse_text(text, key_values, foreign.as_deref_mut())?;
                self.variable_data = vec![0.0; self.variable_numbers.len()];
                self.evaluate_list(None);
                self.context = real;
            }
            self.min_write_idx = self.variable_data.len();
            self.expression_list = self.parse_text(text, None, foreign.as_deref_mut())?;
            let names: &[&str] = if self.is_way { &WAY_VARS } else { &NODE_VARS };
            self.n_build_in = names.len();
            self.build_in_idx = names.iter().map(|n| self.get_variable_idx(n, false)).collect();
            let mut data = vec![0.0; self.variable_numbers.len()];
            data[..self.min_write_idx].copy_from_slice(&self.variable_data[..self.min_write_idx]);
            self.variable_data = data;
            Ok(())
        })();
        if let Err(e) = res {
            return Err(format!("ParseException {file_name}: {e}"));
        }
        if self.expression_list.is_empty() {
            return Err(format!("{file_name} does not contain expressions for context {} (old version?)", self.context));
        }
        Ok(())
    }

    fn parse_text(
        &mut self,
        text: &str,
        key_values: Option<&[(String, String)]>,
        mut foreign: Option<&mut ExprContext>,
    ) -> ParseResult<Vec<u32>> {
        self.tok = Some(Tokenizer { chars: text.chars().collect(), pos: 0, reader_done: false });
        let mut result = Vec::new();
        if let Some(kv) = key_values {
            for (k, v) in kv {
                result.push(self.create_assign_from_key_value(k, v)?);
            }
        }
        loop {
            match self.parse(0, None, foreign.as_deref_mut())? {
                Some(e) => result.push(e),
                None => break,
            }
        }
        self.tok = None;
        Ok(result)
    }

    fn create_assign_from_key_value(&mut self, key: &str, value: &str) -> ParseResult<u32> {
        let mut e = Expr::new(ASSIGN_EXP);
        e.variable_idx = self.get_variable_idx(key, true);
        let mut op1 = Expr::new(NUMBER_EXP);
        op1.number_value = parse_java_float(value).ok_or_else(|| format!("bad number for {key}: {value}"))?;
        op1.do_not_change = true;
        let op1_id = self.push(op1);
        e.op1 = op1_id;
        self.last_assigned[e.variable_idx as usize] = op1_id;
        Ok(self.push(e))
    }

    fn push(&mut self, e: Expr) -> u32 {
        self.exprs.push(e);
        (self.exprs.len() - 1) as u32
    }

    fn raw_token(&mut self) -> Option<String> {
        let mut sb = String::new();
        let mut sbcom = String::new();
        let mut in_comment = false;
        loop {
            let c = {
                let t = self.tok.as_mut().unwrap();
                if t.reader_done || t.pos >= t.chars.len() {
                    None
                } else {
                    t.pos += 1;
                    Some(t.chars[t.pos - 1])
                }
            };
            let Some(c) = c else {
                if sb.is_empty() {
                    return None;
                }
                self.tok.as_mut().unwrap().reader_done = true;
                return Some(sb);
            };
            if in_comment {
                sbcom.push(c);
                if c == '\r' || c == '\n' {
                    in_comment = false;
                }
                if !in_comment {
                    self.check_no_start_way_comment(&sbcom);
                    sbcom.clear();
                }
                continue;
            }
            if is_java_whitespace(c) {
                if !sb.is_empty() {
                    return Some(sb);
                }
                continue;
            }
            if c == '#' && sb.is_empty() {
                in_comment = true;
            } else {
                sb.push(c);
            }
        }
    }

    fn check_no_start_way_comment(&mut self, sbcom: &str) {
        if !self.variable_numbers.contains_key("check_start_way") || !self.no_start_ways.is_empty() || !sbcom.contains("noStartWay") {
            return;
        }
        let var = sbcom.trim();
        let savar: Vec<&str> = var.split('|').collect();
        if savar.len() != 4 {
            return;
        }
        let s3 = savar[3];
        let var = s3[s3.find('=').map(|i| i + 1).unwrap_or(0)..].trim();
        for s in var.split(';') {
            let sa2: Vec<&str> = s.split(',').collect();
            if sa2.len() < 2 {
                break;
            }
            let nidx = self.get_lookup_name_idx(sa2[0]);
            if nidx == -1 {
                break;
            }
            let vidx = self.get_lookup_value_idx(nidx as usize, sa2[1]);
            self.no_start_ways.push(nidx);
            self.no_start_ways.push(vidx);
        }
    }

    fn parse_token(&mut self) -> Option<String> {
        loop {
            let token = self.raw_token()?;
            if let Some(c) = token.strip_prefix("---context:") {
                self.in_our_context = c == self.context;
            } else if let Some(m) = token.strip_prefix("---model:") {
                self.model_class = Some(m.trim().to_string());
            } else if self.in_our_context {
                return Some(token);
            }
        }
    }

    fn check_expected_token(&mut self, expected: &str) -> ParseResult<()> {
        let token = self.parse_token();
        if token.as_deref() != Some(expected) {
            return Err(format!("unexpected token: {}, expected: {expected}", token.unwrap_or_else(|| "null".into())));
        }
        Ok(())
    }

    fn parse(&mut self, level: i32, optional_token: Option<&str>, mut foreign: Option<&mut ExprContext>) -> ParseResult<Option<u32>> {
        let Some(mut e) = self.parse_raw(level, optional_token, foreign.as_deref_mut())? else {
            return Ok(None);
        };
        let ex = self.exprs[e as usize];
        if ex.typ == ASSIGN_EXP {
            let before = self.last_assigned[ex.variable_idx as usize];
            if before != NONE && self.exprs[before as usize].do_not_change {
                self.exprs[e as usize].op1 = before;
                self.exprs[before as usize].do_not_change = false;
            }
            let op1 = self.exprs[e as usize].op1;
            self.last_assigned[ex.variable_idx as usize] = op1;
        } else if ex.typ == VARIABLE_EXP {
            let ae = self.last_assigned[ex.variable_idx as usize];
            if ae != NONE && self.exprs[ae as usize].typ == NUMBER_EXP {
                e = ae;
            }
        } else {
            e = self.try_collapse(e);
            e = self.try_evaluate_constant(e)?;
        }
        if level == 0 {
            self.mark_lookup_idx_used(e);
        }
        Ok(Some(e))
    }

    fn mark_lookup_idx_used(&mut self, e: u32) {
        let ex = self.exprs[e as usize];
        if ex.lookup_name_idx >= 0 && (ex.lookup_name_idx as usize) < self.lookup_idx_used.len() {
            self.lookup_idx_used[ex.lookup_name_idx as usize] = true;
        }
        for op in [ex.op1, ex.op2, ex.op3] {
            if op != NONE {
                self.mark_lookup_idx_used(op);
            }
        }
    }

    fn try_collapse(&self, e: u32) -> u32 {
        let ex = self.exprs[e as usize];
        let is_num = |id: u32| self.exprs[id as usize].typ == NUMBER_EXP;
        let num = |id: u32| self.exprs[id as usize].number_value;
        match ex.typ {
            OR_EXP => {
                if is_num(ex.op1) {
                    if num(ex.op1) != 0.0 { ex.op1 } else { ex.op2 }
                } else if is_num(ex.op2) {
                    if num(ex.op2) != 0.0 { ex.op2 } else { ex.op1 }
                } else {
                    e
                }
            }
            AND_EXP => {
                if is_num(ex.op1) {
                    if num(ex.op1) == 0.0 { ex.op1 } else { ex.op2 }
                } else if is_num(ex.op2) {
                    if num(ex.op2) == 0.0 { ex.op2 } else { ex.op1 }
                } else {
                    e
                }
            }
            ADD_EXP => {
                if is_num(ex.op1) {
                    if num(ex.op1) == 0.0 { ex.op2 } else { e }
                } else if is_num(ex.op2) {
                    if num(ex.op2) == 0.0 { ex.op1 } else { e }
                } else {
                    e
                }
            }
            SWITCH_EXP => {
                if is_num(ex.op1) {
                    if num(ex.op1) == 0.0 { ex.op3 } else { ex.op2 }
                } else {
                    e
                }
            }
            _ => e,
        }
    }

    fn try_evaluate_constant(&mut self, e: u32) -> ParseResult<u32> {
        let ex = self.exprs[e as usize];
        let is_num = |id: u32| id == NONE || self.exprs[id as usize].typ == NUMBER_EXP;
        if ex.op1 != NONE && is_num(ex.op1) && is_num(ex.op2) && is_num(ex.op3) {
            if ex.typ == DIVIDE_EXP && self.exprs[ex.op2 as usize].number_value == 0.0 {
                return Err("div by zero".into());
            }
            let v = self.eval(e, None);
            let mut n = Expr::new(NUMBER_EXP);
            n.number_value = v;
            return Ok(self.push(n));
        }
        Ok(e)
    }

    fn parse_raw(&mut self, level: i32, optional_token: Option<&str>, mut foreign: Option<&mut ExprContext>) -> ParseResult<Option<u32>> {
        let mut brackets = false;
        let mut operator = self.parse_token();
        if let Some(ot) = optional_token
            && operator.as_deref() == Some(ot)
        {
            operator = self.parse_token();
        }
        if operator.as_deref() == Some("(") {
            brackets = true;
            operator = self.parse_token();
        }
        let Some(operator) = operator else {
            if level == 0 {
                return Ok(None);
            }
            return Err("unexpected end of file".into());
        };
        if level == 0 && operator != "assign" {
            return Err(format!("operator {operator} is invalid on toplevel (only 'assign' allowed)"));
        }
        let mut exp = Expr::new(0);
        let mut nops = 3;
        let mut if_then_else = false;
        match operator.as_str() {
            "switch" => exp.typ = SWITCH_EXP,
            "if" => {
                exp.typ = SWITCH_EXP;
                if_then_else = true;
            }
            _ => {
                nops = 2;
                exp.typ = match operator.as_str() {
                    "or" => OR_EXP,
                    "and" => AND_EXP,
                    "multiply" => MULTIPLY_EXP,
                    "divide" => DIVIDE_EXP,
                    "add" => ADD_EXP,
                    "max" => MAX_EXP,
                    "min" => MIN_EXP,
                    "equal" => EQUAL_EXP,
                    "greater" => GREATER_EXP,
                    "sub" => SUB_EXP,
                    "lesser" => LESSER_EXP,
                    "xor" => XOR_EXP,
                    _ => 0,
                };
                if exp.typ == 0 {
                    nops = 1;
                    if operator == "assign" {
                        if level > 0 {
                            return Err("assign operator within expression".into());
                        }
                        exp.typ = ASSIGN_EXP;
                        let variable = self.parse_token().ok_or("unexpected end of file")?;
                        if variable.contains('=') {
                            return Err(format!("variable name cannot contain '=': {variable}"));
                        }
                        if variable.contains(':') {
                            return Err(format!("cannot assign context-prefixed variable: {variable}"));
                        }
                        exp.variable_idx = self.get_variable_idx(&variable, true);
                        if (exp.variable_idx as usize) < self.min_write_idx {
                            return Err(format!("cannot assign to readonly variable {variable}"));
                        }
                    } else if operator == "not" {
                        exp.typ = NOT_EXP;
                    } else {
                        nops = 0;
                        if let Some(idx) = operator.find('=') {
                            exp.typ = LOOKUP_EXP;
                            let name = &operator[..idx];
                            let values = &operator[idx + 1..];
                            exp.lookup_name_idx = self.get_lookup_name_idx(name);
                            if exp.lookup_name_idx < 0 {
                                return Err(format!("unknown lookup name: {name}"));
                            }
                            let tokens: Vec<&str> = values.split('|').filter(|s| !s.is_empty()).collect();
                            let nt = tokens.len();
                            let nt2 = if nt == 0 { 1 } else { nt };
                            exp.lv_start = self.lv_pool.len() as u32;
                            exp.lv_len = nt2 as u32;
                            for ti in 0..nt2 {
                                let value = if ti < nt { tokens[ti] } else { "" };
                                let vi = self.get_lookup_value_idx(exp.lookup_name_idx as usize, value);
                                if vi < 0 {
                                    return Err(format!("unknown lookup value: {value}"));
                                }
                                self.lv_pool.push(vi);
                            }
                        } else if let Some(idx) = operator.find(':') {
                            if let Some(name) = operator.strip_prefix("v:") {
                                exp.typ = VARIABLE_GET_EXP;
                                exp.lookup_name_idx = self.get_lookup_name_idx(name);
                            } else {
                                let context = &operator[..idx];
                                let varname = &operator[idx + 1..];
                                exp.typ = FOREIGN_VARIABLE_EXP;
                                let f = match foreign.as_deref_mut() {
                                    Some(f) if f.context == context => f,
                                    _ => return Err(format!("unknown foreign context: {context}")),
                                };
                                exp.variable_idx = f.get_output_variable_index(varname, true)? as i32;
                            }
                        } else {
                            let vidx = self.get_variable_idx(&operator, false);
                            if vidx >= 0 {
                                exp.typ = VARIABLE_EXP;
                                exp.variable_idx = vidx;
                            } else if operator == "true" {
                                exp.number_value = 1.0;
                                exp.typ = NUMBER_EXP;
                            } else if operator == "false" {
                                exp.number_value = 0.0;
                                exp.typ = NUMBER_EXP;
                            } else {
                                match parse_java_float(&operator) {
                                    Some(v) => {
                                        exp.number_value = v;
                                        exp.typ = NUMBER_EXP;
                                    }
                                    None => return Err(format!("unknown expression: {operator}")),
                                }
                            }
                        }
                    }
                }
            }
        }
        if nops > 0 {
            let opt = if exp.typ == ASSIGN_EXP { Some("=") } else { None };
            exp.op1 = self.parse(level + 1, opt, foreign.as_deref_mut())?.ok_or("unexpected end of file")?;
        }
        if nops > 1 {
            if if_then_else {
                self.check_expected_token("then")?;
            }
            exp.op2 = self.parse(level + 1, None, foreign.as_deref_mut())?.ok_or("unexpected end of file")?;
        }
        if nops > 2 {
            if if_then_else {
                self.check_expected_token("else")?;
            }
            exp.op3 = self.parse(level + 1, None, foreign.as_deref_mut())?.ok_or("unexpected end of file")?;
        }
        if brackets {
            self.check_expected_token(")")?;
        }
        Ok(Some(self.push(exp)))
    }
}

fn is_java_whitespace(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r' | '\u{1C}' | '\u{1D}' | '\u{1E}' | '\u{1F}')
        || (c.is_whitespace() && c != '\u{A0}' && c != '\u{2007}' && c != '\u{202F}')
}
