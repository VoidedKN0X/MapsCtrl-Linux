//! Low level helpers ported from `btools.util`: bit coding, CRC, the cheap ruler,
//! the angle meter, BRouter's `SortedHeap` and Java-compatible number formatting.

use std::sync::OnceLock;

// ---------------------------------------------------------------- CRC32

static CRC_TABLE: OnceLock<[u32; 256]> = OnceLock::new();

fn crc_table() -> &'static [u32; 256] {
    CRC_TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (n, e) in t.iter_mut().enumerate() {
            let mut c = n as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
            }
            *e = c;
        }
        t
    })
}

/// `Crc32.crc`: note BRouter does not invert the result.
pub fn crc32(ab: &[u8]) -> i32 {
    let t = crc_table();
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in ab {
        // Java: (crc ^ ab[j]) & 0xff with ab[j] sign extended; the low byte is the same.
        crc = (crc >> 8) ^ t[((crc ^ b as u32) & 0xff) as usize];
    }
    crc as i32
}

// ---------------------------------------------------------------- byte reader

/// `ByteDataReader` over a slice.
pub struct ByteReader<'a> {
    pub ab: &'a [u8],
    pub pos: usize,
    pub end: usize,
}

impl<'a> ByteReader<'a> {
    pub fn new(ab: &'a [u8]) -> Self {
        ByteReader { ab, pos: 0, end: ab.len() }
    }
    pub fn read_int(&mut self) -> i32 {
        let v = i32::from_be_bytes([self.ab[self.pos], self.ab[self.pos + 1], self.ab[self.pos + 2], self.ab[self.pos + 3]]);
        self.pos += 4;
        v
    }
    pub fn read_long(&mut self) -> i64 {
        let mut b = [0u8; 8];
        b.copy_from_slice(&self.ab[self.pos..self.pos + 8]);
        self.pos += 8;
        i64::from_be_bytes(b)
    }
    pub fn read_byte(&mut self) -> i8 {
        let v = self.ab[self.pos] as i8;
        self.pos += 1;
        v
    }
    pub fn read_var_length_unsigned(&mut self) -> i32 {
        let mut b = self.ab[self.pos] as i8;
        self.pos += 1;
        let mut v = (b as i32) & 0x7f;
        if b >= 0 {
            return v;
        }
        b = self.ab[self.pos] as i8;
        self.pos += 1;
        v |= ((b as i32) & 0x7f) << 7;
        if b >= 0 {
            return v;
        }
        b = self.ab[self.pos] as i8;
        self.pos += 1;
        v |= ((b as i32) & 0x7f) << 14;
        if b >= 0 {
            return v;
        }
        b = self.ab[self.pos] as i8;
        self.pos += 1;
        v |= ((b as i32) & 0x7f) << 21;
        if b >= 0 {
            return v;
        }
        b = self.ab[self.pos] as i8;
        self.pos += 1;
        v |= ((b as i32) & 0xf) << 28;
        v
    }
    pub fn read_var_length_signed(&mut self) -> i32 {
        let v = self.read_var_length_unsigned();
        if v & 1 == 0 { v >> 1 } else { -(v >> 1) }
    }
    pub fn has_more_data(&self) -> bool {
        self.pos < self.end
    }
}

/// `ByteDataWriter.writeVarLengthUnsigned` / signed, appending to a Vec.
pub fn write_var_length_unsigned(out: &mut Vec<u8>, v: i32) {
    let mut v = v as u32;
    for _ in 0..4 {
        let i7 = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(i7);
            return;
        }
        out.push(i7 | 0x80);
    }
    out.push(v as u8);
}

pub fn write_var_length_signed(out: &mut Vec<u8>, v: i32) {
    let u = if v < 0 { ((v.wrapping_neg()) << 1) | 1 } else { v << 1 };
    write_var_length_unsigned(out, u);
}

// ---------------------------------------------------------------- bit coder

struct VlTables {
    values: [i32; 4096],
    length: [i32; 4096],
}

static VL_TABLES: OnceLock<VlTables> = OnceLock::new();

fn vl_tables() -> &'static VlTables {
    VL_TABLES.get_or_init(|| {
        let mut values = [0i32; 4096];
        let mut length = [0i32; 4096];
        for i in 0..4096 {
            let v = 0x1000 + i as u32;
            let bytes = [(v & 0xff) as u8, (v >> 8) as u8, 0, 0, 0, 0, 0, 0];
            let mut bc = BitReader::new(&bytes);
            let b0 = bc.get_reading_bit_position();
            values[i] = bc.decode_var_bits2();
            length[i] = bc.get_reading_bit_position() - b0;
        }
        VlTables { values, length }
    })
}

static REVERSE_BYTE: OnceLock<[u32; 256]> = OnceLock::new();

fn reverse_byte() -> &'static [u32; 256] {
    REVERSE_BYTE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (b, e) in t.iter_mut().enumerate() {
            let mut r = 0u32;
            for i in 0..8 {
                if b & (1 << i) != 0 {
                    r |= 1 << (7 - i);
                }
            }
            *e = r;
        }
        t
    })
}

static NOISY_BITS: OnceLock<[i32; 1024]> = OnceLock::new();

fn noisy_bits() -> &'static [i32; 1024] {
    NOISY_BITS.get_or_init(|| {
        let mut t = [0i32; 1024];
        for (i, e) in t.iter_mut().enumerate() {
            let mut p = i;
            let mut n = 0;
            while p > 2 {
                n += 1;
                p >>= 1;
            }
            *e = n;
        }
        t
    })
}

/// Read side of `BitCoderContext` + `StatCoderContext`.
pub struct BitReader<'a> {
    ab: &'a [u8],
    idx_max: i32,
    idx: i32,
    bits: i32,
    b: u32,
}

impl<'a> BitReader<'a> {
    pub fn new(ab: &'a [u8]) -> Self {
        BitReader { ab, idx_max: ab.len() as i32 - 1, idx: -1, bits: 0, b: 0 }
    }

    #[inline]
    fn next_byte(&mut self) -> u32 {
        self.idx += 1;
        // Java would throw ArrayIndexOutOfBounds here; reading zeros is the safe equivalent
        // for well-formed data.
        self.ab.get(self.idx as usize).copied().unwrap_or(0) as u32
    }

    pub fn decode_var_bits2(&mut self) -> i32 {
        let mut range: i32 = 0;
        while !self.decode_bit() {
            range = range.wrapping_mul(2).wrapping_add(1);
            if range < 0 {
                break;
            }
        }
        range.wrapping_add(self.decode_bounded(range))
    }

    pub fn decode_var_bits(&mut self) -> i32 {
        self.fill_buffer();
        let t = vl_tables();
        let b12 = (self.b & 0xfff) as usize;
        let len = t.length[b12];
        if len <= 12 {
            self.b >>= len;
            self.bits -= len;
            return t.values[b12];
        }
        if len <= 23 {
            let len2 = len >> 1;
            self.b >>= len2 + 1;
            let mut mask: u32 = 0xffff_ffffu32 >> (32 - len2);
            mask = mask.wrapping_add(self.b & mask);
            self.b >>= len2;
            self.bits -= len;
            return mask as i32;
        }
        if self.b & 0xff_ffff != 0 {
            self.b >>= 12;
            let len3 = 1 + (t.length[(self.b & 0xfff) as usize] >> 1);
            self.b >>= len3;
            let len2 = 11 + len3;
            self.bits -= len2 + 1;
            self.fill_buffer();
            let mut mask: u32 = 0xffff_ffffu32 >> (32 - len2);
            mask = mask.wrapping_add(self.b & mask);
            self.b >>= len2;
            self.bits -= len2;
            return mask as i32;
        }
        self.decode_var_bits2()
    }

    #[inline]
    pub fn decode_bit(&mut self) -> bool {
        if self.bits == 0 {
            self.bits = 8;
            self.b = self.next_byte();
        }
        let v = self.b & 1 != 0;
        self.b >>= 1;
        self.bits -= 1;
        v
    }

    pub fn decode_bounded(&mut self, max: i32) -> i32 {
        let mut value: i32 = 0;
        let mut im: i32 = 1;
        while (value | im) <= max && im > 0 {
            if self.bits == 0 {
                self.bits = 8;
                self.b = self.next_byte();
            }
            if self.b & 1 != 0 {
                value |= im;
            }
            self.b >>= 1;
            self.bits -= 1;
            im = im.wrapping_shl(1);
        }
        value
    }

    pub fn decode_bits(&mut self, count: i32) -> i32 {
        self.fill_buffer();
        let mask: u32 = if count == 0 { 0 } else { 0xffff_ffffu32 >> (32 - count) };
        let value = self.b & mask;
        self.b = if count >= 32 { 0 } else { self.b >> count };
        self.bits -= count;
        value as i32
    }

    pub fn decode_bits_reverse(&mut self, count: i32) -> i32 {
        let rb = reverse_byte();
        let mut count = count;
        self.fill_buffer();
        let mut value: u32 = 0;
        while count > 8 {
            value = (value << 8) | rb[(self.b & 0xff) as usize];
            self.b >>= 8;
            count -= 8;
            self.bits -= 8;
            self.fill_buffer();
        }
        value = (value << count) | (rb[(self.b & 0xff) as usize] >> (8 - count));
        self.bits -= count;
        self.b >>= count;
        value as i32
    }

    fn fill_buffer(&mut self) {
        while self.bits < 24 {
            let i = self.idx;
            self.idx += 1;
            if i < self.idx_max {
                self.b |= (self.ab[self.idx as usize] as u32) << self.bits;
            }
            self.bits += 8;
        }
    }

    pub fn get_reading_bit_position(&self) -> i32 {
        (self.idx << 3) + 8 - self.bits
    }

    // ---- StatCoderContext

    pub fn decode_noisy_number(&mut self, noisybits: i32) -> i32 {
        let value = self.decode_bits(noisybits);
        value | (self.decode_var_bits() << noisybits)
    }

    pub fn decode_noisy_diff(&mut self, noisybits: i32) -> i32 {
        let mut value = 0;
        if noisybits > 0 {
            value = self.decode_bits(noisybits) - (1 << (noisybits - 1));
        }
        let mut val2 = self.decode_var_bits() << noisybits;
        if val2 != 0 && self.decode_bit() {
            val2 = -val2;
        }
        value + val2
    }

    pub fn decode_predicted_value(&mut self, predictor: i32) -> i32 {
        let mut p = if predictor < 0 { -predictor } else { predictor };
        let mut noisybits = 0;
        while p > 1023 {
            noisybits += 1;
            p >>= 1;
        }
        predictor + self.decode_noisy_diff(noisybits + noisy_bits()[p as usize])
    }

    pub fn decode_sorted_array(&mut self, values: &mut [i32], offset: usize, subsize: i32, nextbitpos: i32, value: i32) {
        let mut value = value;
        if subsize == 1 {
            if nextbitpos >= 0 {
                value |= self.decode_bits_reverse(nextbitpos + 1);
            }
            values[offset] = value;
            return;
        }
        if nextbitpos < 0 {
            for v in values.iter_mut().skip(offset).take(subsize.max(0) as usize) {
                *v = value;
            }
            return;
        }
        let size1 = self.decode_bounded(subsize);
        let size2 = subsize - size1;
        if size1 > 0 {
            self.decode_sorted_array(values, offset, size1, nextbitpos - 1, value);
        }
        if size2 > 0 {
            self.decode_sorted_array(values, offset + size1 as usize, size2, nextbitpos - 1, value | (1 << nextbitpos));
        }
    }
}

/// Write side of `BitCoderContext` (only what the tag re-encoding needs).
#[derive(Default)]
pub struct BitWriter {
    pub out: Vec<u8>,
    bitpos: usize,
}

impl BitWriter {
    pub fn encode_bit(&mut self, v: bool) {
        if self.bitpos & 7 == 0 {
            self.out.push(0);
        }
        if v {
            let last = self.out.len() - 1;
            self.out[last] |= 1 << (self.bitpos & 7);
        }
        self.bitpos += 1;
    }
    pub fn encode_bounded(&mut self, max: i32, value: i32) {
        let mut max = max;
        let mut im: i32 = 1;
        while im <= max && im > 0 {
            if value & im != 0 {
                self.encode_bit(true);
                max -= im;
            } else {
                self.encode_bit(false);
            }
            im = im.wrapping_shl(1);
        }
    }
    pub fn encode_var_bits(&mut self, value: i32) {
        let mut value = value;
        let mut range: i32 = 0;
        while value > range {
            self.encode_bit(false);
            value -= range + 1;
            range = 2 * range + 1;
        }
        self.encode_bit(true);
        self.encode_bounded(range, value);
    }
}

// ---------------------------------------------------------------- cheap ruler

const ILATLNG_TO_LATLNG: f64 = 1e-6;
pub const DEG_TO_RAD: f64 = std::f64::consts::PI / 180.0;

static SCALE_CACHE: OnceLock<Vec<[f64; 2]>> = OnceLock::new();

fn calc_kx_ky(ilat: i32) -> [f64; 2] {
    let lat = DEG_TO_RAD * (ilat as f64 * ILATLNG_TO_LATLNG - 90.0);
    let cos = lat.cos();
    let cos2 = 2.0 * cos * cos - 1.0;
    let cos3 = 2.0 * cos * cos2 - cos;
    let cos4 = 2.0 * cos * cos3 - cos2;
    let cos5 = 2.0 * cos * cos4 - cos3;
    [
        (111.41513 * cos - 0.09455 * cos3 + 0.00012 * cos5) * ILATLNG_TO_LATLNG * 1000.0,
        (111.13209 - 0.56605 * cos2 + 0.0012 * cos4) * ILATLNG_TO_LATLNG * 1000.0,
    ]
}

/// `CheapRuler.getLonLatToMeterScales`
#[inline]
pub fn lon_lat_to_meter_scales(ilat: i32) -> [f64; 2] {
    let c = SCALE_CACHE.get_or_init(|| (0..1800).map(|i| calc_kx_ky(i * 100000 + 50000)).collect());
    let i = (ilat / 100000).clamp(0, 1799) as usize;
    c[i]
}

/// `CheapRuler.distance` in meters.
#[inline]
pub fn distance(ilon1: i32, ilat1: i32, ilon2: i32, ilat2: i32) -> f64 {
    let kxky = lon_lat_to_meter_scales(ilat1.wrapping_add(ilat2) >> 1);
    let dlon = (ilon1 - ilon2) as f64 * kxky[0];
    let dlat = (ilat1 - ilat2) as f64 * kxky[1];
    (dlat * dlat + dlon * dlon).sqrt()
}

/// `OsmNode.calcDistance`: rounded, at least 1.
#[inline]
pub fn calc_distance(ilon1: i32, ilat1: i32, ilon2: i32, ilat2: i32) -> i32 {
    java_round(distance(ilon1, ilat1, ilon2, ilat2)).max(1) as i32
}

/// Java `Math.round(double)`: floor(x + 0.5) as long.
#[inline]
pub fn java_round(x: f64) -> i64 {
    if x.is_nan() {
        return 0;
    }
    (x + 0.5).floor() as i64
}

/// `CheapAngleMeter`
#[derive(Default, Clone)]
pub struct AngleMeter {
    pub cosangle: f64,
}

impl AngleMeter {
    pub fn calc_angle(&mut self, lon0: i32, lat0: i32, lon1: i32, lat1: i32, lon2: i32, lat2: i32) -> f64 {
        let s = lon_lat_to_meter_scales(lat1);
        let (lon2m, lat2m) = (s[0], s[1]);
        let dx10 = (lon1 - lon0) as f64 * lon2m;
        let dy10 = (lat1 - lat0) as f64 * lat2m;
        let dx21 = (lon2 - lon1) as f64 * lon2m;
        let dy21 = (lat2 - lat1) as f64 * lat2m;
        let dd = ((dx10 * dx10 + dy10 * dy10) * (dx21 * dx21 + dy21 * dy21)).sqrt();
        if dd == 0.0 {
            self.cosangle = 1.0;
            return 0.0;
        }
        let mut sinp = (dy10 * dx21 - dx10 * dy21) / dd;
        let cosp = (dy10 * dy21 + dx10 * dx21) / dd;
        self.cosangle = cosp;
        let mut offset = 0.0;
        let mut s2 = sinp * sinp;
        if s2 > 0.5 {
            if sinp > 0.0 {
                offset = 90.0;
                sinp = -cosp;
            } else {
                offset = -90.0;
                sinp = cosp;
            }
            s2 = cosp * cosp;
        } else if cosp < 0.0 {
            sinp = -sinp;
            offset = if sinp > 0.0 { -180.0 } else { 180.0 };
        }
        offset + sinp * (57.4539 + s2 * (9.57565 + s2 * (4.30904 + s2 * 2.56491)))
    }
}

pub fn get_angle(lon1: i32, lat1: i32, lon2: i32, lat2: i32) -> f64 {
    let xdiff = (lat2 - lat1) as f64;
    let ydiff = (lon2 - lon1) as f64;
    ydiff.atan2(xdiff).to_degrees()
}

pub fn get_direction(lon1: i32, lat1: i32, lon2: i32, lat2: i32) -> f64 {
    normalize(get_angle(lon1, lat1, lon2, lat2))
}

pub fn normalize(a: f64) -> f64 {
    if a >= 360.0 {
        a - 360.0 * ((a / 360.0) as i32) as f64
    } else if a < 0.0 {
        a - 360.0 * (((a / 360.0) as i32) - 1) as f64
    } else {
        a
    }
}

pub fn get_difference_from_direction(b1: f64, b2: f64) -> f64 {
    let mut r = (b2 - b1) % 360.0;
    if r < -180.0 {
        r += 360.0;
    }
    if r >= 180.0 {
        r -= 360.0;
    }
    r.abs()
}

// ---------------------------------------------------------------- SortedHeap


struct Bin<T> {
    next: Option<usize>,
    next_non_empty: Option<usize>,
    binsize: usize,
    al: Vec<i32>,
    vla: Vec<Option<T>>,
    lv: i32,
    lp: usize,
}

impl<T> Bin<T> {
    fn new(binsize: usize) -> Self {
        let mut vla = Vec::with_capacity(binsize);
        vla.resize_with(binsize, || None);
        Bin { next: None, next_non_empty: None, binsize, al: vec![0; binsize], vla, lv: 0, lp: binsize }
    }
}

/// Exact port of `btools.util.SortedHeap` (same ordering of equal keys).
pub struct SortedHeap<T> {
    size: usize,
    bins: Vec<Bin<T>>, // 0 = first, 1 = second, then the chain second.next...
    first_non_empty: Option<usize>,
}

impl<T> Default for SortedHeap<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> SortedHeap<T> {
    pub fn new() -> Self {
        SortedHeap { size: 0, bins: vec![Bin::new(4), Bin::new(4)], first_non_empty: None }
    }

    pub fn clear(&mut self) {
        *self = Self::new();
    }

    pub fn size(&self) -> usize {
        self.size
    }

    fn get_min_bin(&self, start: usize) -> usize {
        let mut min_bin = start;
        let mut bin = start;
        for _ in 0..31 {
            match self.bins[bin].next_non_empty {
                None => return min_bin,
                Some(b) => {
                    bin = b;
                    if self.bins[bin].lv < self.bins[min_bin].lv {
                        min_bin = bin;
                    }
                }
            }
        }
        min_bin
    }

    fn unlink(&mut self, this: usize) {
        let mut ne = self.first_non_empty.expect("unlink on empty");
        if ne == this {
            self.first_non_empty = self.bins[this].next_non_empty;
            return;
        }
        loop {
            let next = self.bins[ne].next_non_empty.expect("bin chain broken");
            if next == this {
                self.bins[ne].next_non_empty = self.bins[this].next_non_empty;
                return;
            }
            ne = next;
        }
    }

    fn drop_lowest(&mut self, b: usize) -> T {
        let lp_old = self.bins[b].lp;
        self.bins[b].lp += 1;
        if self.bins[b].lp == self.bins[b].binsize {
            self.unlink(b);
        } else {
            let lp = self.bins[b].lp;
            self.bins[b].lv = self.bins[b].al[lp];
        }
        self.bins[b].vla[lp_old].take().expect("empty heap slot")
    }

    /// All values currently in the heap (any order).
    pub fn values(&self) -> impl Iterator<Item = &T> {
        self.bins.iter().flat_map(|b| b.vla.iter().flatten())
    }

    pub fn pop_lowest(&mut self) -> Option<T> {
        let first = self.first_non_empty?;
        self.size -= 1;
        let min_bin = self.get_min_bin(first);
        Some(self.drop_lowest(min_bin))
    }

    fn add4(&mut self, b: usize, key: i32, value: T) {
        let bin = &mut self.bins[b];
        let mut p = bin.lp;
        bin.lp -= 1;
        if p == 4 || key < bin.al[p] {
            bin.al[p - 1] = key;
            bin.lv = key;
            bin.vla[p - 1] = Some(value);
            return;
        }
        bin.al[p - 1] = bin.al[p];
        bin.lv = bin.al[p];
        bin.vla[p - 1] = bin.vla[p].take();
        p += 1;
        if p == 4 || key < bin.al[p] {
            bin.al[p - 1] = key;
            bin.vla[p - 1] = Some(value);
            return;
        }
        bin.al[p - 1] = bin.al[p];
        bin.vla[p - 1] = bin.vla[p].take();
        p += 1;
        if p == 4 || key < bin.al[p] {
            bin.al[p - 1] = key;
            bin.vla[p - 1] = Some(value);
            return;
        }
        bin.al[p - 1] = bin.al[p];
        bin.vla[p - 1] = bin.vla[p].take();
        bin.al[p] = key;
        bin.vla[p] = Some(value);
    }

    pub fn add(&mut self, key: i32, value: T) {
        self.size += 1;
        if self.bins[0].lp == 0 && self.bins[1].lp == 0 {
            self.sort_up();
        }
        if self.bins[0].lp > 0 {
            self.add4(0, key, value);
            if self.first_non_empty != Some(0) {
                self.bins[0].next_non_empty = self.first_non_empty;
                self.first_non_empty = Some(0);
            }
        } else {
            self.add4(1, key, value);
            if self.bins[0].next_non_empty != Some(1) {
                self.bins[1].next_non_empty = self.bins[0].next_non_empty;
                self.bins[0].next_non_empty = Some(1);
            }
        }
    }

    fn bin_next(&mut self, b: usize) -> usize {
        if let Some(n) = self.bins[b].next {
            return n;
        }
        let size = self.bins[b].binsize << 1;
        self.bins.push(Bin::new(size));
        let n = self.bins.len() - 1;
        self.bins[b].next = Some(n);
        n
    }

    fn sort_up(&mut self) {
        let mut cnt = 8usize;
        let mut tbin = 1usize;
        let mut last_non_empty = 1usize;
        loop {
            tbin = self.bin_next(tbin);
            let nentries = self.bins[tbin].binsize - self.bins[tbin].lp;
            if nentries > 0 {
                cnt += nentries;
                last_non_empty = tbin;
            }
            if cnt <= self.bins[tbin].binsize {
                break;
            }
        }
        let binsize = self.bins[tbin].binsize;
        let mut tp = binsize - cnt;
        let other_non_empty = self.bins[last_non_empty].next_non_empty;
        self.bins[last_non_empty].next_non_empty = None;
        // merge into temporary arrays first (tbin itself may be a source)
        let mut keys: Vec<i32> = Vec::with_capacity(cnt);
        let mut vals: Vec<T> = Vec::with_capacity(cnt);
        while let Some(first) = self.first_non_empty {
            let min_bin = self.get_min_bin(first);
            keys.push(self.bins[min_bin].lv);
            vals.push(self.drop_lowest(min_bin));
        }
        for (k, v) in keys.into_iter().zip(vals) {
            self.bins[tbin].al[tp] = k;
            self.bins[tbin].vla[tp] = Some(v);
            tp += 1;
        }
        let tp = binsize - cnt;
        self.bins[tbin].lp = tp;
        self.bins[tbin].lv = self.bins[tbin].al[tp];
        self.bins[tbin].next_non_empty = other_non_empty;
        self.first_non_empty = Some(tbin);
    }
}

// ---------------------------------------------------------------- Java number formatting / parsing

/// `Float.parseFloat` (decimal forms only, which is all BRouter data uses).
pub fn parse_java_float(s: &str) -> Option<f32> {
    parse_java_double_str(s).map(|s| s.parse::<f32>().ok()).flatten()
}

/// `Double.parseDouble`
pub fn parse_java_double(s: &str) -> Option<f64> {
    parse_java_double_str(s).map(|s| s.parse::<f64>().ok()).flatten()
}

fn parse_java_double_str(s: &str) -> Option<String> {
    let t = s.trim_matches(|c: char| c <= ' ');
    if t.is_empty() {
        return None;
    }
    let (sign, body) = match t.as_bytes()[0] {
        b'+' => ("", &t[1..]),
        b'-' => ("-", &t[1..]),
        _ => ("", t),
    };
    if body == "Infinity" {
        return Some(format!("{sign}inf"));
    }
    if body == "NaN" {
        return Some("NaN".to_string());
    }
    let body = body.strip_suffix(['f', 'F', 'd', 'D']).unwrap_or(body);
    // digits, optional '.', digits, optional exponent
    let bytes = body.as_bytes();
    let mut i = 0;
    let mut digits = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
        digits += 1;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return None;
    }
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        i += 1;
        if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
            i += 1;
        }
        let st = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if st == i {
            return None;
        }
    }
    if i != bytes.len() {
        return None;
    }
    let mut out = String::with_capacity(body.len() + 2);
    out.push_str(sign);
    if body.starts_with('.') {
        out.push('0');
    }
    out.push_str(body);
    if out.ends_with('.') {
        out.push('0');
    }
    Some(out.replace(".e", ".0e").replace(".E", ".0E"))
}

fn java_style(repr: String, exp_form: impl Fn() -> String, abs: f64) -> String {
    if abs == 0.0 || (1e-3..1e7).contains(&abs) {
        if repr.contains('.') || repr.contains("inf") || repr.contains("NaN") {
            repr
        } else {
            format!("{repr}.0")
        }
    } else {
        exp_form()
    }
}

fn exp_to_java(e: String) -> String {
    // Rust: "1.234e-5" / "1e7" -> Java: "1.234E-5" / "1.0E7"
    let (m, x) = e.split_once('e').unwrap_or((&e, "0"));
    let m = if m.contains('.') { m.to_string() } else { format!("{m}.0") };
    format!("{m}E{x}")
}

/// `Double.toString`
pub fn java_double_to_string(v: f64) -> String {
    if v.is_nan() {
        return "NaN".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    java_style(format!("{v}"), || exp_to_java(format!("{v:e}")), v.abs())
}

/// `Float.toString`
pub fn java_float_to_string(v: f32) -> String {
    if v.is_nan() {
        return "NaN".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    java_style(format!("{v}"), || exp_to_java(format!("{v:e}")), (v as f64).abs())
}

/// `DecimalFormat("0.###")` with Locale.ENGLISH, HALF_EVEN, for a float value.
pub fn format_0_3(v: f32) -> String {
    let s = format!("{:.3}", v as f64);
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    if s == "-0" { "-0".to_string() } else { s }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitcoder_roundtrip() {
        let mut w = BitWriter::default();
        let vals: Vec<i32> = (0..31).map(|i| (1 << i) + 3).chain((0..100000).step_by(13)).collect();
        for &v in &vals {
            w.encode_var_bits(v);
        }
        let data = w.out.clone();
        let mut r = BitReader::new(&data);
        for &v in &vals {
            assert_eq!(r.decode_var_bits(), v);
        }
    }

    #[test]
    fn sorted_heap_order() {
        let mut h = SortedHeap::new();
        let mut keys = Vec::new();
        let mut x: u32 = 12345;
        for i in 0..5000 {
            x = x.wrapping_mul(1103515245).wrapping_add(12345);
            let k = (x >> 16) as i32 % 1000;
            h.add(k, (k, i));
            keys.push(k);
            if i % 3 == 0 {
                h.pop_lowest();
            }
        }
        let mut last = i32::MIN;
        while let Some((k, _)) = h.pop_lowest() {
            assert!(k >= last);
            last = k;
        }
    }

    #[test]
    fn java_formats() {
        assert_eq!(java_double_to_string(105.0), "105.0");
        assert_eq!(java_double_to_string(12.25), "12.25");
        assert_eq!(java_double_to_string(1.0e7), "1.0E7");
        assert_eq!(java_float_to_string(0.3), "0.3");
        assert_eq!(java_float_to_string(50.0), "50.0");
        assert_eq!(format_0_3(1.23456), "1.235");
        assert_eq!(format_0_3(2.0), "2");
        assert_eq!(parse_java_float("4d"), Some(4.0));
        assert_eq!(parse_java_float(".5"), Some(0.5));
        assert_eq!(parse_java_float("abc"), None);
        assert_eq!(crc32(b""), -1);
    }
}

#[cfg(test)]
mod heap_java_test {
    use super::SortedHeap;
    #[test]
    fn heap_matches_java_sequence() {
        let mut h: SortedHeap<i64> = SortedHeap::new();
        let mut x: u64 = 12345;
        let mut fp: i64 = 0;
        let mut id: i64 = 0;
        for i in 0..3_000_000i64 {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let r = ((x >> 33) % 100) as i64;
            if r < 55 {
                let key = ((x >> 40) % 50) as i64 + i / 1000;
                h.add(key as i32, id);
                id += 1;
            } else {
                let v = h.pop_lowest().unwrap_or(-1);
                fp = fp.wrapping_mul(31).wrapping_add(v);
            }
        }
        // value printed by the same sequence on btools.util.SortedHeap (Java)
        assert_eq!(fp, 1464064199073565419);
    }
}

// ---------------------------------------------------------------- fast hashing

/// FxHash-style hasher (std's SipHash is needlessly slow for the internal maps).
#[derive(Default, Clone, Copy)]
pub struct FxHasher {
    hash: u64,
}

const FX_SEED: u64 = 0x51_7c_c1_b7_27_22_0a_95;

impl std::hash::Hasher for FxHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut chunks = bytes.chunks_exact(8);
        for c in &mut chunks {
            let v = u64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]);
            self.hash = (self.hash.rotate_left(5) ^ v).wrapping_mul(FX_SEED);
        }
        for &b in chunks.remainder() {
            self.hash = (self.hash.rotate_left(5) ^ b as u64).wrapping_mul(FX_SEED);
        }
    }
    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.hash = (self.hash.rotate_left(5) ^ i).wrapping_mul(FX_SEED);
    }
    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.write_u64(i as u64);
    }
    #[inline]
    fn finish(&self) -> u64 {
        self.hash
    }
}

pub type FxBuild = std::hash::BuildHasherDefault<FxHasher>;
pub type FxHashMap<K, V> = std::collections::HashMap<K, V, FxBuild>;
