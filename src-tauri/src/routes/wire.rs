//! FIT wire format. Keep unmodified native and developer bytes for same-format
//! edits. Decode compressed time headers to ordinary timestamp fields on rewrite.
use anyhow::{ensure, Context, Result};

pub fn crc(bytes: &[u8]) -> u16 {
    let mut crc = 0u16;
    for b in bytes {
        crc ^= *b as u16;
        for _ in 0..8 {
            crc = (crc >> 1) ^ if crc & 1 != 0 { 0xa001 } else { 0 };
        }
    }
    crc
}

#[derive(Clone, Debug)]
pub struct Field {
    pub id: u8,
    pub ty: u8,
    pub data: Vec<u8>,
    pub dev: bool,
}
impl Field {
    pub fn new(id: u8, ty: u8, data: impl Into<Vec<u8>>) -> Self {
        Self {
            id,
            ty,
            data: data.into(),
            dev: false,
        }
    }
    pub fn int(id: u8, ty: u8, n: i64) -> Self {
        let size = match ty & 31 {
            3 | 4 | 11 => 2,
            5 | 6 | 12 => 4,
            _ => 1,
        };
        Self::new(id, ty, n.to_le_bytes()[..size].to_vec())
    }
    pub fn string(id: u8, s: &str) -> Result<Self> {
        ensure!(
            s.len() < 255 && !s.contains('\0'),
            "FIT names must be less than 255 UTF-8 bytes."
        );
        let mut data = s.as_bytes().to_vec();
        data.push(0);
        Ok(Self::new(id, 7, data))
    }
}
pub fn en(id: u8, n: u8) -> Field {
    Field::int(id, 0, n as i64)
}
pub fn u16f(id: u8, n: u16) -> Field {
    Field::int(id, 0x84, n as i64)
}
pub fn u32f(id: u8, n: u32) -> Field {
    Field::int(id, 0x86, n as i64)
}

#[derive(Default)]
pub struct Message {
    pub num: u16,
    pub fields: Vec<Field>,
    pub be: bool,
}

impl Message {
    pub fn get(&self, id: u8) -> Option<&[u8]> {
        self.fields
            .iter()
            .find(|f| !f.dev && f.id == id)
            .map(|f| f.data.as_slice())
    }
    pub fn number(&self, id: u8) -> Option<u32> {
        let data = self.get(id)?;
        match data.len() {
            1 => Some(data[0] as u32),
            2 => Some(word(data, self.be) as u32),
            4 => {
                let a = data.try_into().ok()?;
                Some(if self.be {
                    u32::from_be_bytes(a)
                } else {
                    u32::from_le_bytes(a)
                })
            }
            _ => None,
        }
    }
    pub fn drop_field(&mut self, id: u8) {
        self.fields.retain(|f| f.dev || f.id != id);
    }
    pub fn set(&mut self, mut field: Field) {
        if self.be && field.ty & 128 != 0 {
            field.data.reverse();
        }
        self.drop_field(field.id);
        self.fields.push(field);
    }
}

#[derive(Default)]
pub struct Encoder {
    payload: Vec<u8>,
    last: Vec<u8>,
}

impl Encoder {
    pub fn push(&mut self, num: u16, fields: Vec<Field>) -> Result<()> {
        self.write(Message {
            num,
            fields,
            be: false,
        })
    }
    pub fn write(&mut self, msg: Message) -> Result<()> {
        let dev = msg.fields.iter().filter(|f| f.dev).count();
        let native = msg.fields.len() - dev;
        ensure!(native <= 255 && dev <= 255, "Too many FIT fields.");
        let mut definition = vec![if dev > 0 { 0x60 } else { 0x40 }, 0, msg.be as u8];
        definition.extend(if msg.be {
            msg.num.to_be_bytes()
        } else {
            msg.num.to_le_bytes()
        });
        for (is_dev, len) in [(false, native), (true, dev)] {
            if is_dev && len == 0 {
                break;
            }
            definition.push(len as u8);
            for f in msg.fields.iter().filter(|f| f.dev == is_dev) {
                ensure!((1..=255).contains(&f.data.len()), "Invalid FIT field size.");
                definition.extend([f.id, f.data.len() as u8, f.ty]);
            }
        }
        if self.last != definition {
            self.payload.extend(&definition);
            self.last = definition;
        }
        self.payload.push(0);
        for is_dev in [false, true] {
            for f in msg.fields.iter().filter(|f| f.dev == is_dev) {
                self.payload.extend(&f.data);
            }
        }
        Ok(())
    }

    pub fn finish(self) -> Vec<u8> {
        let mut bytes = vec![14, 0x20];
        bytes.extend(21223u16.to_le_bytes());
        bytes.extend((self.payload.len() as u32).to_le_bytes());
        bytes.extend(b".FIT");
        bytes.extend(crc(&bytes).to_le_bytes());
        bytes.extend(self.payload);
        bytes.extend(crc(&bytes).to_le_bytes());
        bytes
    }
}

fn word(bytes: &[u8], be: bool) -> u16 {
    let a = [bytes[0], bytes[1]];
    if be {
        u16::from_be_bytes(a)
    } else {
        u16::from_le_bytes(a)
    }
}
fn take<'a>(bytes: &mut &'a [u8], size: usize) -> Result<&'a [u8]> {
    let (out, rest) = bytes
        .split_at_checked(size)
        .context("Truncated FIT message")?;
    *bytes = rest;
    Ok(out)
}
#[derive(Default)]
struct Definition {
    number: u16,
    be: bool,
    fields: Vec<([u8; 3], bool)>,
}

pub fn visit(bytes: &[u8], mut process: impl FnMut(Message) -> Result<()>) -> Result<()> {
    ensure!(
        bytes.len() >= 14 && matches!(bytes[0], 12 | 14) && &bytes[8..12] == b".FIT",
        "Invalid FIT header."
    );
    let header = bytes[0] as usize;
    let size = u32::from_le_bytes(bytes[4..8].try_into()?) as usize;
    ensure!(
        bytes.len() == header + size + 2,
        "Truncated or chained FIT file. Use a single complete file."
    );
    ensure!(
        header == 12 || word(&bytes[12..], false) == 0 || crc(&bytes[..14]) == 0,
        "FIT header CRC failed."
    );
    let end = header + size;
    let check = word(&bytes[end..], false);
    ensure!(
        crc(&bytes[..end]) == check || (header == 14 && crc(&bytes[14..end]) == check),
        "FIT data CRC failed."
    );
    let mut input = &bytes[header..end];
    let mut defs: [Option<Definition>; 16] = Default::default();
    let mut time = 0;
    while !input.is_empty() {
        let h = take(&mut input, 1)?[0];
        let compressed = h & 128 != 0;
        let idx = if compressed { (h >> 5) & 3 } else { h & 15 } as usize;
        if !compressed && h & 64 != 0 {
            let head = take(&mut input, 4)?;
            let be = head[1] == 1;
            let mut d = Definition {
                number: word(&head[2..], be),
                be,
                ..Default::default()
            };
            for dev in [false, true] {
                if dev && h & 32 == 0 {
                    break;
                }
                let count = take(&mut input, 1)?[0];
                for _ in 0..count {
                    let def = take(&mut input, 3)?;
                    ensure!(def[1] > 0, "Zero-length FIT field.");
                    d.fields.push((def.try_into()?, dev));
                }
            }
            defs[idx] = Some(d);
        } else {
            let def = defs[idx].as_ref().context("Missing FIT definition")?;
            let mut msg = Message {
                num: def.number,
                be: def.be,
                fields: Vec::with_capacity(def.fields.len()),
            };
            for &([id, size, ty], dev) in &def.fields {
                msg.fields.push(Field {
                    id,
                    ty,
                    dev,
                    data: take(&mut input, size as usize)?.to_vec(),
                });
            }
            if compressed {
                let offset = (h & 31) as u32;
                time = ((time & !31) + offset)
                    .checked_add(if offset < (time & 31) { 32 } else { 0 })
                    .context("Invalid compressed timestamp")?;
                msg.set(u32f(253, time));
            } else if let Some(t) = msg.number(253) {
                time = t;
            }
            process(msg)?;
        }
    }
    Ok(())
}
