//! The AI Usage tab: shows quota/usage percentages for Claude, ChatGPT, and Gemini.

use crate::config::Rgba;
use crate::events::AppEvent;
use crate::i18n::tr;
use crate::layout::RectF;
use crate::panels::{Ctx, Panel, PanelId};
use crate::ui::brand::Brands;
use crate::ui::hit::{Action, HitRegion};
use crate::ui::painter::{Align, Painter, TextStyle};

use super::{ProviderQuota, ensure_override_file, load};

#[derive(Clone, Debug, PartialEq)]
pub enum AiUsageAction {
    Open(usize),
    Refresh,
    EditFile,
}

pub struct AiUsagePanel {
    items: Vec<ProviderQuota>,
    brands: Brands,
}

impl Default for AiUsagePanel {
    fn default() -> Self {
        Self { items: load(), brands: Brands::default() }
    }
}

fn bar_color(pct: f32, accent: Rgba) -> Rgba {
    if pct >= 85.0 {
        Rgba(0xEF, 0x44, 0x44, 0xFF)
    } else if pct >= 60.0 {
        Rgba(0xF5, 0x9E, 0x0B, 0xFF)
    } else {
        accent
    }
}

impl Panel for AiUsagePanel {
    fn id(&self) -> PanelId {
        PanelId::AiUsage
    }

    fn on_open(&mut self, _ctx: &mut Ctx) {
        self.items = load();
    }

    fn on_close(&mut self, _ctx: &mut Ctx) {}

    fn on_event(&mut self, _e: &AppEvent, _ctx: &mut Ctx) -> bool {
        false
    }

    fn draw(&mut self, p: &mut Painter, area: RectF, hits: &mut Vec<HitRegion>) {
        let theme = p.theme.clone();
        let Rgba(r, g, b, _) = theme.text;
        let card_bg = Rgba(r, g, b, 0x12);
        let track_bg = Rgba(r, g, b, 0x20);

        let btn_h = 26.0;
        let gap = 10.0;
        let footer_y = area.y + area.h - btn_h - 4.0;
        let cards_h = (footer_y - area.y - 12.0).max(80.0);
        let n = self.items.len().max(1) as f32;
        let card_w = (area.w - gap * (n - 1.0)) / n;

        for (i, item) in self.items.iter().enumerate() {
            let x = area.x + i as f32 * (card_w + gap);
            let card = RectF { x, y: area.y + 4.0, w: card_w, h: cards_h };
            p.round_rect(card, 14.0, card_bg);
            p.light_as(card, 14.0);
            hits.push(HitRegion { rect: card, action: Action::AiUsage(AiUsageAction::Open(i)), drag: false });

            // Brand icon + provider name
            let pad = 12.0;
            let icon_r = RectF { x: card.x + pad, y: card.y + pad, w: 18.0, h: 18.0 };
            self.brands.draw(p, item.brand, icon_r);
            let name_st = TextStyle { size: 13.0, weight: 600, color: theme.text, ..TextStyle::default() };
            p.text(item.name, RectF { x: icon_r.x + 24.0, y: icon_r.y - 1.0, w: card.w - pad * 2.0 - 24.0, h: 20.0 }, &name_st);

            // Big percentage readout
            let pct_text = match item.percent {
                Some(v) => format!("{:.0}%", v.round()),
                None => "--%".to_string(),
            };
            let pct_color = item.percent.map(|v| bar_color(v, theme.accent)).unwrap_or(theme.subtext);
            let pct_st = TextStyle { size: 28.0, weight: 700, color: pct_color, mono: true, ..TextStyle::default() };
            let pct_y = card.y + 42.0;
            p.text(&pct_text, RectF { x: card.x + pad, y: pct_y, w: card.w - pad * 2.0, h: 34.0 }, &pct_st);

            // Progress bar
            let bar = RectF { x: card.x + pad, y: pct_y + 40.0, w: card.w - pad * 2.0, h: 6.0 };
            p.round_rect(bar, 3.0, track_bg);
            if let Some(v) = item.percent {
                let fill_w = (bar.w * (v / 100.0).clamp(0.0, 1.0)).max(if v > 0.0 { 4.0 } else { 0.0 });
                if fill_w > 0.0 {
                    p.round_rect(RectF { w: fill_w, ..bar }, 3.0, pct_color);
                }
            }

            // Subtitle (window label + reset countdown, or hint)
            let sub = if item.percent.is_some() {
                match (&item.label.is_empty(), &item.resets) {
                    (false, Some(res)) => format!("{} · {}", item.label, res),
                    (false, None) => item.label.clone(),
                    (true, Some(res)) => res.clone(),
                    (true, None) => tr("Active").to_string(),
                }
            } else {
                tr("No quota data").to_string()
            };
            let sub_st = TextStyle { size: 11.0, color: theme.subtext, ..TextStyle::default() };
            p.text(&sub, RectF { x: card.x + pad, y: bar.y + 12.0, w: card.w - pad * 2.0, h: 16.0 }, &sub_st);
        }

        // Bottom hint & action buttons
        let hint_st = TextStyle { size: 11.0, color: theme.subtext, ..TextStyle::default() };
        p.text(tr("Click a card to open usage"), RectF { x: area.x + 2.0, y: footer_y, w: area.w - 190.0, h: btn_h }, &hint_st);

        let edit_w = 88.0;
        let ref_w = 84.0;
        let ref_r = RectF { x: area.x + area.w - ref_w, y: footer_y, w: ref_w, h: btn_h };
        let edit_r = RectF { x: ref_r.x - 8.0 - edit_w, y: footer_y, w: edit_w, h: btn_h };
        let btn_st = TextStyle { size: 11.5, weight: 600, color: theme.text, align: Align::Center, ..TextStyle::default() };
        for (rect, label, action) in [
            (edit_r, tr("Edit file"), AiUsageAction::EditFile),
            (ref_r, tr("Refresh"), AiUsageAction::Refresh),
        ] {
            p.round_rect(rect, btn_h / 2.0, card_bg);
            p.light_as(rect, btn_h / 2.0);
            p.text(label, rect, &btn_st);
            hits.push(HitRegion { rect, action: Action::AiUsage(action), drag: false });
        }
    }

    fn on_action(&mut self, a: &Action, ctx: &mut Ctx) -> bool {
        let Action::AiUsage(act) = a else { return false };
        match act {
            AiUsageAction::Open(i) => {
                if let Some(item) = self.items.get(*i) {
                    crate::controls::system::open(item.usage_url);
                    ctx.tx.send(AppEvent::CloseIsland);
                }
                false
            }
            AiUsageAction::Refresh => {
                self.items = load();
                true
            }
            AiUsageAction::EditFile => {
                if let Some(p) = ensure_override_file() {
                    crate::controls::system::open(&p.to_string_lossy());
                }
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::painter::shot;

    #[test]
    #[ignore = "a picture to look at"]
    fn picture_aiusage() {
        let mut panel = AiUsagePanel {
            items: vec![
                ProviderQuota { id: "claude", name: "Claude", brand: crate::ui::brand::Brand::Claude, percent: Some(42.0), label: "5h window".into(), resets: Some("2h 15m".into()), usage_url: "" },
                ProviderQuota { id: "chatgpt", name: "ChatGPT", brand: crate::ui::brand::Brand::ChatGpt, percent: Some(74.0), label: "Weekly".into(), resets: Some("3d 4h".into()), usage_url: "" },
                ProviderQuota { id: "gemini", name: "Gemini", brand: crate::ui::brand::Brand::Gemini, percent: Some(91.0), label: "Daily".into(), resets: Some("45m".into()), usage_url: "" },
            ],
            brands: Brands::default(),
        };
        shot::tab(PanelId::AiUsage, |p, area, hits| panel.draw(p, area, hits));
    }
}
