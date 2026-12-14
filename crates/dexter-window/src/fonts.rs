//! System TrueType faces only. Pages cannot select a file or download a font.
use ab_glyph::{Font, FontArc, ScaleFont};
use dexter_engine::{Family, FontMetrics, LU_PER_PX, Lu, Mask, Raster};
use std::{cell::RefCell, collections::HashMap, path::PathBuf, rc::Rc};

type Key = (Family, bool);
type GlyphKey = (Family, bool, Lu, char);
#[derive(Default)]
struct Cache {
    bytes: usize,
    items: HashMap<GlyphKey, Rc<Mask>>,
}
#[derive(Default)]
pub struct Faces {
    loaded: RefCell<HashMap<Key, Option<FontArc>>>,
    glyphs: RefCell<Cache>,
}
impl std::fmt::Debug for Faces {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("System fonts")
    }
}
fn load(family: Family, bold: bool) -> Option<FontArc> {
    let path = if cfg!(windows) {
        let root = PathBuf::from(std::env::var_os("WINDIR")?).join("Fonts");
        let name = match (family, bold) {
            (Family::Serif, false) => "times.ttf",
            (Family::Serif, true) => "timesbd.ttf",
            (Family::Sans, false) => "arial.ttf",
            (Family::Sans, true) => "arialbd.ttf",
            (Family::Mono, false) => "consola.ttf",
            (Family::Mono, true) => "consolab.ttf",
        };
        root.join(name)
    } else {
        let name = match family {
            Family::Serif => "DejaVuSerif",
            Family::Sans => "DejaVuSans",
            Family::Mono => "DejaVuSansMono",
        };
        PathBuf::from(format!(
            "/usr/share/fonts/truetype/dejavu/{name}{}.ttf",
            if bold { "-Bold" } else { "" }
        ))
    };
    if std::fs::metadata(&path).ok()?.len() > 8 * 1024 * 1024 {
        return None;
    }
    FontArc::try_from_vec(std::fs::read(path).ok()?).ok()
}
impl Faces {
    fn face(&self, f: Family, b: bool) -> Option<FontArc> {
        self.loaded
            .borrow_mut()
            .entry((f, b))
            .or_insert_with(|| load(f, b))
            .clone()
    }
}
fn scale(font: &FontArc, size: Lu) -> f32 {
    size as f32 / LU_PER_PX as f32 * font.height_unscaled() / font.units_per_em().unwrap_or(1000.)
}
#[derive(Default)]
pub struct System(pub Rc<Faces>);
impl FontMetrics for System {
    fn advance(&self, text: &str, size: Lu, bold: bool) -> Lu {
        self.measure(text, size, bold, Family::Serif)
    }
    fn measure(&self, text: &str, size: Lu, bold: bool, family: Family) -> Lu {
        let Some(font) = self.0.face(family, bold) else {
            return dexter_engine::MonoMetrics.advance(text, size, bold);
        };
        let scaled = font.as_scaled(scale(&font, size));
        text.chars()
            .filter(|&c| !dexter_engine::is_zero_width(c))
            .fold(0i32, |a, c| {
                let width = (scaled.h_advance(font.glyph_id(c)) * LU_PER_PX as f32).round() as Lu;
                a.saturating_add(width)
            })
    }
    fn raster(&self) -> Option<Rc<dyn Raster>> {
        Some(self.0.clone())
    }
}
impl Raster for Faces {
    fn mask(&self, f: Family, b: bool, size: Lu, c: char) -> Option<Rc<Mask>> {
        if !(1..=256 * LU_PER_PX).contains(&size) {
            return None;
        }
        let key = (f, b, size, c);
        if let Some(hit) = self.glyphs.borrow().items.get(&key) {
            return Some(hit.clone());
        }
        let font = self.face(f, b)?;
        let glyph = font.glyph_id(c).with_scale(scale(&font, size));
        let outline = font.outline_glyph(glyph)?;
        let bounds = outline.px_bounds();
        let (w, h) = (bounds.width() as usize, bounds.height() as usize);
        if w > 512 || h > 512 || w == 0 || h == 0 {
            return None;
        }
        let mut pixels = vec![0; w * h];
        outline.draw(|x, y, a| pixels[y as usize * w + x as usize] = (255. * a).round() as u8);
        let mask = Rc::new(Mask {
            left: bounds.min.x as i32,
            top: bounds.min.y as i32,
            width: w,
            pixels,
        });
        let mut cache = self.glyphs.borrow_mut();
        if cache.bytes + w * h > 2 * 1024 * 1024 || cache.items.len() >= 4096 {
            cache.items.clear();
            cache.bytes = 0;
        }
        cache.bytes += w * h;
        cache.items.insert(key, mask.clone());
        Some(mask)
    }
}
pub fn page(doc: dexter_engine::Document) -> dexter_engine::Page {
    dexter_engine::Page::with(doc, Box::new(System::default()), Default::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use dexter_engine::{Frame, Viewport};
    #[test]
    fn proportional_advances_and_smooth_coverage() {
        let fonts = System::default();
        if fonts.0.face(Family::Serif, false).is_none() {
            return;
        }
        let size = 22 * LU_PER_PX;
        assert!(fonts.advance("WWW", size, false) > fonts.advance("iii", size, false));
        let mask = fonts.0.mask(Family::Serif, false, size, 'O').unwrap();
        assert!(mask.pixels.iter().any(|p| *p > 0 && *p < 255));
        assert!(Rc::ptr_eq(
            &mask,
            &fonts.0.mask(Family::Serif, false, size, 'O').unwrap()
        ));
        assert!(
            fonts
                .0
                .mask(Family::Sans, false, 10000 * LU_PER_PX, 'W')
                .is_none()
        );
    }
    #[test]
    fn outline_scroll_is_exact() {
        let data = include_str!("../../../fixtures/reader.html");
        let mut v = Viewport::new(page(dexter_engine::parse(data).unwrap()));
        let mut reference = page(dexter_engine::parse(data).unwrap());
        let mut frame = Frame::new();
        v.resize(380, 183);
        for y in (0..44).chain((0..44).rev()) {
            let pos = y * 15;
            v.scroll_to(pos);
            v.update().unwrap();
            reference.render(380, 183, pos, &mut frame).unwrap();
            assert_eq!(v.frame(), Some(&frame), "scroll {pos}");
        }
    }
    #[test]
    fn css_family_inherits() {
        let p=page(dexter_engine::parse("<style>div{font-family:Arial,sans-serif}#a{font-family:monospace}</style><div><span id=a>A</span><span id=b>B</span></div>").unwrap());
        for (id, f) in [("a", Family::Mono), ("b", Family::Sans)] {
            let n = p.document().element_by_id(id).unwrap();
            assert_eq!(p.styles().get(n).unwrap().family, f);
        }
    }
}
