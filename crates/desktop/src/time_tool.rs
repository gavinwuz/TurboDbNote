use crate::locale::t;
use chrono::{Datelike, TimeZone, Timelike};
use gpui::{prelude::*, *};
use gpui_component::{
    ActiveTheme, StyledExt,
    button::Button,
    input::{Input, InputEvent, InputState},
};

pub struct TimeTool {
    window: AnyWindowHandle,
    stamp: Entity<InputState>,
    parts: Vec<Entity<InputState>>,
    synced: Vec<String>,
    invalid: bool,
    _subs: Vec<Subscription>,
}
impl TimeTool {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let now = chrono::Local::now();
        let stamp =
            cx.new(|cx| InputState::new(window, cx).default_value(now.timestamp().to_string()));
        let parts: Vec<_> = [
            now.year().to_string(),
            now.month().to_string(),
            now.day().to_string(),
            now.hour().to_string(),
            now.minute().to_string(),
            now.second().to_string(),
        ]
        .into_iter()
        .map(|v| cx.new(|cx| InputState::new(window, cx).default_value(v)))
        .collect();
        let mut subs = Vec::new();
        for (index, field) in std::iter::once(&stamp).chain(parts.iter()).enumerate() {
            subs.push(
                cx.subscribe(field, move |this, field, event: &InputEvent, cx| {
                    let value = field.read(cx).value().to_string();
                    if matches!(event, InputEvent::Change) && this.synced[index] != value {
                        this.synced[index] = value;
                        let owner = cx.entity().downgrade();
                        let window = this.window;
                        cx.defer(move |cx| {
                            let _ = window.update(cx, |_, window, cx| {
                                let _ =
                                    owner.update(cx, |this, cx| this.convert(index, window, cx));
                            });
                        });
                    }
                }),
            );
        }
        let synced = std::iter::once(&stamp)
            .chain(parts.iter())
            .map(|v| v.read(cx).value().to_string())
            .collect();
        Self {
            window: window.window_handle(),
            stamp,
            parts,
            synced,
            invalid: false,
            _subs: subs,
        }
    }
    fn convert(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let date = if index == 0 {
            self.stamp
                .read(cx)
                .value()
                .trim()
                .parse::<i64>()
                .ok()
                .and_then(|n| {
                    if n.unsigned_abs() < 100_000_000_000 {
                        chrono::DateTime::from_timestamp(n, 0)
                    } else {
                        chrono::DateTime::from_timestamp_millis(n)
                    }
                })
                .map(|d| d.with_timezone(&chrono::Local))
        } else {
            let values: Option<Vec<i32>> = self
                .parts
                .iter()
                .map(|v| v.read(cx).value().parse().ok())
                .collect();
            values.and_then(|v| date_from_parts(&v))
        };
        self.invalid = date.is_none();
        if let Some(date) = date {
            if index == 0 {
                for (i, (field, value)) in self
                    .parts
                    .iter()
                    .zip([
                        date.year().to_string(),
                        date.month().to_string(),
                        date.day().to_string(),
                        date.hour().to_string(),
                        date.minute().to_string(),
                        date.second().to_string(),
                    ])
                    .enumerate()
                {
                    self.synced[i + 1] = value.clone();
                    field.update(cx, |s, cx| s.set_value(value, window, cx));
                }
            } else {
                self.synced[0] = date.timestamp().to_string();
                self.stamp.update(cx, |s, cx| {
                    s.set_value(date.timestamp().to_string(), window, cx)
                });
            }
        }
        cx.notify();
    }
}
fn date_from_parts(v: &[i32]) -> Option<chrono::DateTime<chrono::Local>> {
    if v.len() != 6 {
        return None;
    }
    chrono::Local
        .with_ymd_and_hms(
            v[0],
            v[1].try_into().ok()?,
            v[2].try_into().ok()?,
            v[3].try_into().ok()?,
            v[4].try_into().ok()?,
            v[5].try_into().ok()?,
        )
        .single()
}
impl Render for TimeTool {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .v_flex()
            .p_3()
            .gap_3()
            .child(
                div()
                    .h_flex()
                    .justify_between()
                    .child(t(cx, "tools.timestamp"))
                    .child(
                        div()
                            .h_flex()
                            .gap_2()
                            .child(
                                Button::new("time-now")
                                    .label(t(cx, "tools.time.now"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.stamp.update(cx, |s, cx| {
                                            s.set_value(
                                                chrono::Local::now().timestamp().to_string(),
                                                window,
                                                cx,
                                            )
                                        });
                                    })),
                            )
                            .child(
                                Button::new("time-paste")
                                    .label(t(cx, "tools.paste"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        if let Some(text) =
                                            cx.read_from_clipboard().and_then(|c| c.text())
                                        {
                                            this.stamp
                                                .update(cx, |s, cx| s.set_value(text, window, cx));
                                        }
                                    })),
                            )
                            .child(
                                Button::new("time-copy")
                                    .label(t(cx, "tools.copy"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            this.stamp.read(cx).value().to_string(),
                                        ));
                                    })),
                            ),
                    ),
            )
            .child(Input::new(&self.stamp).cleanable(true).w_full())
            .child(t(cx, "tools.time.local"))
            .child(
                div().h_flex().gap_2().children(
                    self.parts
                        .iter()
                        .zip([
                            "tools.time.year",
                            "tools.time.month",
                            "tools.time.day",
                            "tools.time.hour",
                            "tools.time.minute",
                            "tools.time.second",
                        ])
                        .map(|(field, key)| {
                            div()
                                .v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_2()
                                .child(t(cx, key))
                                .child(Input::new(field).cleanable(true).w_full())
                        }),
                ),
            )
            .when(self.invalid, |el| {
                el.child(
                    div()
                        .text_color(cx.theme().danger)
                        .child(t(cx, "tools.time.invalid")),
                )
            })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn dates_reject_invalid_components() {
        assert!(date_from_parts(&[2026, 12, 4, 23, 40, 24]).is_some());
        for date in [
            [2026, 2, 30, 0, 0, 0],
            [2026, -1, 4, 0, 0, 0],
            [2026, 12, 4, 24, 0, 0],
        ] {
            assert!(date_from_parts(&date).is_none());
        }
    }
}
