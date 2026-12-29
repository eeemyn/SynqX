//! Grundfarben (sRGB oder Display P3) direkt aus dem H.265-Strom lesen.
//! Windows meldet sie nicht: Der HEVC-Decoder gibt auch bei Display P3 keine P3-Angabe weiter.

/// Bits lesen (`None` am Ende der Daten)
struct Bits<'a> {
    d: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    fn u(&mut self, n: u32) -> Option<u32> {
        let mut v = 0;
        for _ in 0..n {
            let byte = *self.d.get(self.pos / 8)?;
            v = (v << 1) | ((byte >> (7 - self.pos % 8)) & 1) as u32;
            self.pos += 1;
        }
        Some(v)
    }

    fn flag(&mut self) -> Option<bool> {
        Some(self.u(1)? == 1)
    }

    fn skip(&mut self, n: usize) -> Option<()> {
        self.pos += n;
        (self.pos <= self.d.len() * 8).then_some(())
    }

    /// Exp-Golomb (ue); die Bitzahl ist bei se(v) dieselbe
    fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while !self.flag()? {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        Some(((1u64 << zeros) - 1) as u32 + self.u(zeros)?)
    }
}

/// `colour_primaries` aus dem ersten SPS im Paket (Annex B). `None`: kein SPS dabei oder nicht lesbar,
/// `Some(2)`: im SPS nicht angegeben. 1 = sRGB/BT.709, 11 und 12 = P3.
pub fn primaries(data: &[u8]) -> Option<u8> {
    // SPS steht am Anfang des Pakets: nicht jedes große Bild ganz durchsuchen
    let start = data[..data.len().min(1024)].windows(4).position(|w| w[..3] == [0, 0, 1] && (w[3] >> 1) & 0x3f == 33)? + 5;
    let nal = data.get(start..)?;
    let end = nal.windows(3).position(|w| w[..2] == [0, 0] && w[2] <= 1).unwrap_or(nal.len());
    // Schutzbytes (00 00 03) entfernen
    let mut raw = Vec::with_capacity(end);
    let mut zeros = 0;
    for &b in &nal[..end] {
        if zeros >= 2 && b == 3 {
            zeros = 0;
            continue;
        }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        raw.push(b);
    }
    parse(&mut Bits { d: &raw, pos: 0 })
}

fn parse(b: &mut Bits) -> Option<u8> {
    b.skip(4)?;
    let sub = b.u(3)? as usize;
    b.skip(1 + 88 + 8)?; // Profil und Level
    let present: Vec<(bool, bool)> = (0..sub).map(|_| Some((b.flag()?, b.flag()?))).collect::<Option<_>>()?;
    if sub > 0 {
        b.skip((8 - sub) * 2)?;
    }
    for (profile, level) in present {
        b.skip(profile as usize * 88 + level as usize * 8)?;
    }
    b.ue()?;
    if b.ue()? == 3 {
        b.skip(1)?;
    }
    b.ue()?;
    b.ue()?;
    if b.flag()? {
        for _ in 0..4 {
            b.ue()?;
        }
    }
    b.ue()?;
    b.ue()?;
    let poc_bits = b.ue().filter(|v| *v <= 12)? + 4;
    let all = b.flag()?;
    for _ in 0..if all { sub + 1 } else { 1 } * 3 {
        b.ue()?;
    }
    for _ in 0..6 {
        b.ue()?;
    }
    if b.flag()? && b.flag()? {
        scaling_lists(b)?;
    }
    b.skip(2)?;
    if b.flag()? {
        b.skip(8)?;
        b.ue()?;
        b.ue()?;
        b.skip(1)?;
    }
    ref_pic_sets(b)?;
    if b.flag()? {
        for _ in 0..b.ue()?.min(33) {
            b.skip(poc_bits as usize + 1)?;
        }
    }
    b.skip(2)?;
    if !b.flag()? {
        return Some(2); // keine Angaben zur Darstellung
    }
    if b.flag()? && b.u(8)? == 255 {
        b.skip(32)?;
    }
    if b.flag()? {
        b.skip(1)?;
    }
    if b.flag()? {
        b.skip(4)?;
        if b.flag()? {
            return Some(b.u(8)? as u8);
        }
    }
    Some(2)
}

fn scaling_lists(b: &mut Bits) -> Option<()> {
    for size in 0..4u32 {
        for _ in 0..if size == 3 { 2 } else { 6 } {
            if !b.flag()? {
                b.ue()?;
                continue;
            }
            if size > 1 {
                b.ue()?;
            }
            for _ in 0..64.min(1 << (4 + (size << 1))) {
                b.ue()?;
            }
        }
    }
    Some(())
}

fn ref_pic_sets(b: &mut Bits) -> Option<()> {
    let n = b.ue()?;
    if n > 64 {
        return None;
    }
    let mut deltas = 0; // Anzahl der Bilder im vorigen Satz
    for i in 0..n {
        if i > 0 && b.flag()? {
            b.skip(1)?;
            b.ue()?;
            let mut count = 0;
            for _ in 0..=deltas {
                // benutzt? sonst: trotzdem übernehmen?
                if b.flag()? || b.flag()? {
                    count += 1;
                }
            }
            deltas = count;
        } else {
            deltas = b.ue()?.checked_add(b.ue()?).filter(|d| *d <= 32)?;
            for _ in 0..deltas {
                b.ue()?;
                b.skip(1)?;
            }
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::primaries;

    #[test]
    fn grundfarben_aus_dem_strom() {
        let srgb = include_bytes!("../tests/farben/h265-voll.h265");
        let p3 = include_bytes!("../tests/farben/h265-p3.h265");
        assert_eq!(primaries(srgb), Some(1));
        assert_eq!(primaries(p3), Some(12));
        // abgeschnitten oder verfälscht: nie abstürzen
        for n in 0..200 {
            let _ = primaries(&p3[..n]);
            let mut d = p3[..400].to_vec();
            d[n] ^= 0xff;
            let _ = primaries(&d);
        }
        assert_eq!(primaries(&[]), None);
        assert_eq!(primaries(&[0, 0, 0, 1, 0x26, 1, 2, 3]), None);
    }
}
