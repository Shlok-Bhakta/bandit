//! Draws the games' screens with the firmware's fonts, for looking at on a computer:
//! `cargo run --example preview -- OUT_DIR` writes one .ppm per scene (240×135).

use bandit_games::{Align, Arcade, Canvas, Dir, Finger, Font, Ink, Input, H, PALETTE, W};
use embedded_graphics_core::draw_target::DrawTarget;
use embedded_graphics_core::geometry::{OriginDimensions, Point, Size};
use embedded_graphics_core::pixelcolor::PixelColor;
use embedded_graphics_core::Pixel;
use u8g2_fonts::types::{FontColor, HorizontalAlignment, VerticalPosition};
use u8g2_fonts::{fonts, FontRenderer};

#[derive(Clone, Copy, PartialEq)]
struct Colour(Ink);
impl PixelColor for Colour { type Raw = (); }

struct Image { ink: Vec<Ink> }

impl OriginDimensions for Image {
    fn size(&self) -> Size { Size::new(W as u32, H as u32) }
}

impl DrawTarget for Image {
    type Color = Colour;
    type Error = core::convert::Infallible;
    fn draw_iter<I: IntoIterator<Item = Pixel<Colour>>>(&mut self, pixels: I) -> Result<(), Self::Error> {
        for Pixel(p, c) in pixels { self.fill(p.x, p.y, 1, 1, c.0); }
        Ok(())
    }
}

fn render<F: u8g2_fonts::Font>(image: &mut Image, text: &str, x: i32, y: i32, align: Align, ink: Ink) -> i32 {
    let align = match align { Align::Left => HorizontalAlignment::Left, Align::Center => HorizontalAlignment::Center, Align::Right => HorizontalAlignment::Right };
    let renderer = FontRenderer::new::<F>().with_ignore_unknown_chars(true);
    let _ = renderer.render_aligned(text, Point::new(x, y), VerticalPosition::Baseline, align, FontColor::Transparent(Colour(ink)), image);
    width::<F>(text)
}

fn width<F: u8g2_fonts::Font>(text: &str) -> i32 {
    FontRenderer::new::<F>().with_ignore_unknown_chars(true)
        .get_rendered_dimensions(text, Point::zero(), VerticalPosition::Baseline).map(|d| d.advance.x).unwrap_or(0)
}

impl Canvas for Image {
    fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, ink: Ink) {
        for row in y.max(0)..(y + h).min(H) {
            for col in x.max(0)..(x + w).min(W) { self.ink[(row * W + col) as usize] = ink; }
        }
    }
    fn text(&mut self, text: &str, x: i32, y: i32, font: Font, align: Align, ink: Ink) -> i32 {
        match font {
            Font::Small => render::<fonts::u8g2_font_helvR08_tr>(self, text, x, y, align, ink),
            Font::SmallBold => render::<fonts::u8g2_font_helvB08_tr>(self, text, x, y, align, ink),
            Font::Body => render::<fonts::u8g2_font_helvR10_tr>(self, text, x, y, align, ink),
            Font::BodyBold => render::<fonts::u8g2_font_helvB10_tr>(self, text, x, y, align, ink),
            Font::Title => render::<fonts::u8g2_font_fub14_tr>(self, text, x, y, align, ink),
            Font::Huge => render::<fonts::u8g2_font_fub20_tr>(self, text, x, y, align, ink),
        }
    }
    fn text_width(&self, text: &str, font: Font) -> i32 {
        match font {
            Font::Small => width::<fonts::u8g2_font_helvR08_tr>(text),
            Font::SmallBold => width::<fonts::u8g2_font_helvB08_tr>(text),
            Font::Body => width::<fonts::u8g2_font_helvR10_tr>(text),
            Font::BodyBold => width::<fonts::u8g2_font_helvB10_tr>(text),
            Font::Title => width::<fonts::u8g2_font_fub14_tr>(text),
            Font::Huge => width::<fonts::u8g2_font_fub20_tr>(text),
        }
    }
}

fn save(arcade: &Arcade, dir: &str, name: &str) {
    let mut image = Image { ink: vec![0; (W * H) as usize] };
    arcade.draw(&mut image);
    let mut out = format!("P6 {W} {H} 255\n").into_bytes();
    for ink in &image.ink {
        let c = PALETTE[*ink as usize];
        out.extend([(c >> 16) as u8, (c >> 8) as u8, c as u8]);
    }
    std::fs::write(format!("{dir}/{name}.ppm"), out).unwrap();
}

fn run(arcade: &mut Arcade, steps: u32, each: impl Fn(u32) -> Option<Input>) {
    for i in 0..steps {
        if let Some(input) = each(i) { arcade.input(input); }
        arcade.step(33);
        arcade.pulses();
    }
}

fn main() {
    let dir = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    let tap = Input::Tap(Finger::Index);
    let mut arcade = Arcade::new(12);
    arcade.step(33);
    save(&arcade, &dir, "0-picker");
    for game in 0..bandit_games::GAMES.len() {
        if game > 0 { arcade.input(Input::Swipe(Dir::Right)); run(&mut arcade, 12, |_| None); save(&arcade, &dir, &format!("{game}-picker")); }
        arcade.input(tap);
        arcade.set_tilt(Some(0.0));
        arcade.step(33);
        save(&arcade, &dir, &format!("{game}-a"));
        match arcade.playing().unwrap_or_default() {
            "Rocks" => {
                arcade.input(Input::Tap(Finger::Middle));
                arcade.set_tilt(Some(30.0));
                run(&mut arcade, 50, |_| None);
                arcade.input(Input::Pinch(true));
                run(&mut arcade, 22, |i| (i == 21).then_some(Input::Tap(Finger::Middle)));
            }
            "Flap" => run(&mut arcade, 45, |i| (i % 9 == 0).then_some(tap)),
            "2048" => run(&mut arcade, 40, |i| (i % 4 == 0).then_some(Input::Swipe([Dir::Left, Dir::Down, Dir::Right, Dir::Down][(i / 4 % 4) as usize]))),
            "Chomp" => run(&mut arcade, 160, |i| match i { 0 => Some(Input::Swipe(Dir::Left)), 30 => Some(Input::Swipe(Dir::Up)), 70 => Some(Input::Swipe(Dir::Left)), _ => None }),
            "Safe" => run(&mut arcade, 30, |i| match i { 0 => Some(Input::Pinch(true)), 1..=13 => Some(Input::Dial(1)), _ => None }),
            "Pool" => { run(&mut arcade, 20, |i| (i < 4).then_some(Input::Dial(-1))); run(&mut arcade, 20, |i| (i == 0).then_some(tap)); }
            "Echo" => run(&mut arcade, 30, |i| (i == 0).then_some(tap)),
            _ => {
                arcade.input(tap);
                for i in 0..120 { arcade.set_tilt(Some((i as f32 / 25.0).sin() * 20.0)); arcade.step(33); arcade.pulses(); }
            }
        }
        save(&arcade, &dir, &format!("{game}-b"));
        arcade.input(Input::Back);
    }
}
