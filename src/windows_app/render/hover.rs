use super::super::*;

impl App {
    pub(in crate::windows_app) fn paint_hover_card(
        &self,
        hdc: HDC,
        window: RECT,
        editor_bottom: i32,
    ) {
        let Some(card) = &self.hover_card else { return };
        let margin = self.scale(10);
        let padding = self.scale(12);
        let width = self
            .scale(440)
            .min((window.right - self.editor_left() - margin * 2).max(0));
        if width < self.scale(160) {
            return;
        }
        let c = GdiCanvas(hdc);
        c.use_font(self.ui_font);
        let text_height = c.wrapped_height(None, &card.text, width - padding * 2);
        let height = (text_height + padding * 2).clamp(self.scale(42), self.scale(190));
        let x = card.x.clamp(
            self.editor_left() + margin,
            (window.right - width - margin).max(self.editor_left() + margin),
        );
        let y = if card.y + height > editor_bottom - margin {
            (card.y - height - self.scale(28)).max(self.editor_top())
        } else {
            card.y
        };
        Self::fill(
            hdc,
            RECT {
                left: x,
                top: y,
                right: x + width,
                bottom: y + height,
            },
            self.theme.edge,
        );
        Self::fill(
            hdc,
            RECT {
                left: x + 1,
                top: y + 1,
                right: x + width - 1,
                bottom: y + height - 1,
            },
            ui(24, 38, 60),
        );
        let content = RECT {
            left: x + padding,
            top: y + padding,
            right: x + width - padding,
            bottom: y + height - padding,
        };
        c.wrapped_text(content, None, self.theme.text, &card.text);
    }
}
