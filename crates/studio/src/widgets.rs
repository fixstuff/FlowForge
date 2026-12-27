use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, Vec2 as EguiVec2};
use ff_engine::{
    ArpMode, AudioTelemetry, DrawCmd, DriveMode, FilterMode, Node, NodeKind, OscWave, PinType,
    Value,
};

/// Action requested by a wireless PresetManager or StepSequencer widget during UI rendering.
#[derive(Debug, Clone, Copy)]
pub enum PresetAction {
    Prev(u64),
    Next(u64),
    Select(u64, usize),
    SaveCurrent(u64),
    AddNew(u64),
    SaveSeq(u64),
    LoadSeq(u64),
}

pub fn pin_color(ty: PinType) -> Color32 {
    let [r, g, b] = ty.rgb();
    Color32::from_rgb(r, g, b)
}

pub fn parse_hex_color(hex: &str, fallback: Color32) -> Color32 {
    let s = hex.trim().trim_start_matches('#');
    if s.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&s[0..2], 16),
            u8::from_str_radix(&s[2..4], 16),
            u8::from_str_radix(&s[4..6], 16),
        ) {
            return Color32::from_rgb(r, g, b);
        }
    } else if s.len() == 8 {
        if let (Ok(r), Ok(g), Ok(b), Ok(a)) = (
            u8::from_str_radix(&s[0..2], 16),
            u8::from_str_radix(&s[2..4], 16),
            u8::from_str_radix(&s[4..6], 16),
            u8::from_str_radix(&s[6..8], 16),
        ) {
            return Color32::from_rgba_unmultiplied(r, g, b, a);
        }
    }
    fallback
}

/// Render the live interactive body of any node inside `body_rect`.
/// Used identically on the Schematic Canvas, inside Front Panel Mode,
/// and inside the standalone `ff-runner` player.
pub fn draw_node_body(
    ui: &mut Ui,
    node: &mut Node,
    body_rect: Rect,
    interactive: bool,
    zoom: f32,
    audio: &AudioTelemetry,
    serial_ports: &[String],
) -> Option<PresetAction> {
    let mut preset_action = None;
    let painter = ui.painter_at(body_rect);
    let z = zoom.clamp(0.45, 2.5);

    match &mut node.kind {
        NodeKind::Knob {
            value,
            min,
            max,
            unit,
        } => {
            let knob_r = (body_rect.width().min(body_rect.height() - 18.0 * z) * 0.42).max(12.0);
            let center = Pos2::new(body_rect.center().x, body_rect.top() + knob_r + 6.0 * z);

            if interactive {
                let resp = ui.allocate_rect(body_rect, Sense::click_and_drag());
                if resp.dragged() {
                    let delta = -resp.drag_delta().y as f64;
                    let span = (*max - *min).max(1e-9);
                    *value = (*value + delta * span / 150.0).clamp(*min, *max);
                }
                if resp.double_clicked() {
                    *value = (*min + *max) * 0.5;
                }
            }

            let norm = ((*value - *min) / (*max - *min).max(1e-9)).clamp(0.0, 1.0) as f32;
            let start_ang = 135.0_f32.to_radians();
            let sweep = 270.0_f32.to_radians();
            let cur_ang = start_ang + norm * sweep;

            // Outer track arc
            draw_arc(&painter, center, knob_r + 3.0 * z, start_ang, start_ang + sweep, 3.0 * z, Color32::from_rgb(52, 62, 76));
            draw_arc(&painter, center, knob_r + 3.0 * z, start_ang, cur_ang, 3.2 * z, Color32::from_rgb(56, 206, 108));

            // Metallic dial body
            painter.circle_filled(center, knob_r, Color32::from_rgb(38, 44, 54));
            painter.circle_stroke(center, knob_r, Stroke::new(1.5, Color32::from_rgb(100, 114, 134)));
            painter.circle_filled(center, knob_r * 0.78, Color32::from_rgb(28, 33, 42));

            // Pointer line
            let tip = Pos2::new(
                center.x + cur_ang.cos() * (knob_r * 0.72),
                center.y + cur_ang.sin() * (knob_r * 0.72),
            );
            painter.line_segment([center, tip], Stroke::new(2.5 * z, Color32::from_rgb(240, 204, 78)));

            // Value readout below knob
            let txt = if unit.is_empty() {
                format!("{:.2}", *value)
            } else {
                format!("{:.1} {}", *value, unit)
            };
            painter.text(
                Pos2::new(body_rect.center().x, body_rect.bottom() - 8.0 * z),
                Align2::CENTER_CENTER,
                txt,
                FontId::monospace(10.5 * z),
                Color32::from_rgb(214, 226, 240),
            );
        }

        NodeKind::Slider { value, min, max } => {
            let track = Rect::from_min_max(
                Pos2::new(body_rect.left() + 10.0 * z, body_rect.center().y - 3.0 * z),
                Pos2::new(body_rect.right() - 10.0 * z, body_rect.center().y + 3.0 * z),
            );
            if interactive {
                let resp = ui.allocate_rect(body_rect, Sense::click_and_drag());
                if resp.dragged() || resp.clicked() {
                    if let Some(pos) = resp.interact_pointer_pos() {
                        let t = ((pos.x - track.left()) / track.width().max(1.0)).clamp(0.0, 1.0) as f64;
                        *value = *min + t * (*max - *min);
                    }
                }
            }
            let norm = ((*value - *min) / (*max - *min).max(1e-9)).clamp(0.0, 1.0) as f32;
            painter.rect_filled(track, 3.0, Color32::from_rgb(46, 54, 66));
            let fill = Rect::from_min_max(
                track.min,
                Pos2::new(track.left() + track.width() * norm, track.max.y),
            );
            painter.rect_filled(fill, 3.0, Color32::from_rgb(56, 198, 104));
            let thumb_x = track.left() + track.width() * norm;
            painter.circle_filled(
                Pos2::new(thumb_x, track.center().y),
                7.0 * z,
                Color32::from_rgb(232, 238, 246),
            );
            painter.text(
                Pos2::new(body_rect.center().x, body_rect.bottom() - 8.0 * z),
                Align2::CENTER_CENTER,
                format!("{:.2}", *value),
                FontId::monospace(10.0 * z),
                Color32::from_rgb(205, 218, 232),
            );
        }

        NodeKind::Toggle { state } => {
            let pill = Rect::from_center_size(
                Pos2::new(body_rect.center().x, body_rect.center().y),
                EguiVec2::new(46.0 * z, 22.0 * z),
            );
            if interactive {
                let resp = ui.allocate_rect(body_rect, Sense::click());
                if resp.clicked() {
                    *state = !*state;
                }
            }
            let bg = if *state {
                Color32::from_rgb(44, 168, 86)
            } else {
                Color32::from_rgb(58, 66, 78)
            };
            painter.rect_filled(pill, 11.0 * z, bg);
            painter.rect_stroke(pill, 11.0 * z, Stroke::new(1.0, Color32::from_rgb(110, 124, 142)), StrokeKind::Outside);
            let knob_x = if *state {
                pill.right() - 11.0 * z
            } else {
                pill.left() + 11.0 * z
            };
            painter.circle_filled(Pos2::new(knob_x, pill.center().y), 8.0 * z, Color32::WHITE);
        }

        NodeKind::Button {
            caption,
            pulse_count,
            held,
        } => {
            let btn_rect = body_rect.shrink2(EguiVec2::new(8.0 * z, 6.0 * z));
            if interactive {
                let resp = ui.allocate_rect(btn_rect, Sense::click_and_drag());
                *held = resp.is_pointer_button_down_on();
                if resp.clicked() {
                    *pulse_count += 1;
                }
            }
            let bg = if *held {
                Color32::from_rgb(52, 148, 214)
            } else {
                Color32::from_rgb(52, 64, 80)
            };
            painter.rect_filled(btn_rect, 5.0 * z, bg);
            painter.rect_stroke(
                btn_rect,
                5.0 * z,
                Stroke::new(1.2, Color32::from_rgb(118, 138, 162)),
                StrokeKind::Outside,
            );
            painter.text(
                btn_rect.center(),
                Align2::CENTER_CENTER,
                caption.as_str(),
                FontId::proportional(12.0 * z),
                Color32::WHITE,
            );
        }

        NodeKind::Led { color_on } => {
            let is_on = node
                .input_values
                .first()
                .map(|v| v.as_bool())
                .unwrap_or(false);
            let on_col = parse_hex_color(color_on, Color32::from_rgb(56, 224, 108));
            let r = (body_rect.width().min(body_rect.height()) * 0.30).max(8.0);
            let c = body_rect.center();
            if is_on {
                painter.circle_filled(c, r * 1.45, Color32::from_rgba_unmultiplied(on_col.r(), on_col.g(), on_col.b(), 65));
            }
            painter.circle_filled(
                c,
                r,
                if is_on { on_col } else { Color32::from_rgb(38, 48, 42) },
            );
            painter.circle_stroke(c, r, Stroke::new(1.5, Color32::from_rgb(115, 128, 144)));
        }

        NodeKind::BarMeter { min, max, bipolar } => {
            let val = node
                .input_values
                .first()
                .map(|v| v.as_f64())
                .unwrap_or(0.0);
            let bar_area = Rect::from_min_max(
                Pos2::new(body_rect.left() + 18.0 * z, body_rect.top() + 6.0 * z),
                Pos2::new(body_rect.right() - 10.0 * z, body_rect.bottom() - 18.0 * z),
            );
            painter.rect_filled(bar_area, 3.0, Color32::from_rgb(14, 18, 24));
            painter.rect_stroke(bar_area, 3.0, Stroke::new(1.0, Color32::from_rgb(76, 88, 104)), StrokeKind::Outside);

            let segs = 20;
            let seg_h = (bar_area.height() - 4.0) / segs as f32;
            let norm = ((val - *min) / (*max - *min).max(1e-9)).clamp(0.0, 1.0);
            let zero_norm = ((0.0 - *min) / (*max - *min).max(1e-9)).clamp(0.0, 1.0);

            for i in 0..segs {
                let frac = (i as f64 + 0.5) / segs as f64;
                let lit = if *bipolar {
                    let lo = norm.min(zero_norm);
                    let hi = norm.max(zero_norm);
                    frac >= lo && frac <= hi
                } else {
                    frac <= norm
                };
                let y_bot = bar_area.bottom() - 2.0 - i as f32 * seg_h;
                let y_top = y_bot - seg_h + 1.5;
                let seg_r = Rect::from_min_max(
                    Pos2::new(bar_area.left() + 3.0, y_top),
                    Pos2::new(bar_area.right() - 3.0, y_bot),
                );
                let col = if !lit {
                    Color32::from_rgb(28, 34, 42)
                } else if frac > 0.85 || (*bipolar && frac < 0.15) {
                    Color32::from_rgb(236, 92, 72)
                } else if frac > 0.65 || (*bipolar && frac < 0.35) {
                    Color32::from_rgb(240, 200, 62)
                } else {
                    Color32::from_rgb(56, 212, 108)
                };
                painter.rect_filled(seg_r, 1.0, col);
            }

            // Readout
            painter.text(
                Pos2::new(body_rect.center().x, body_rect.bottom() - 8.0 * z),
                Align2::CENTER_CENTER,
                format!("{:.1}", val),
                FontId::monospace(10.0 * z),
                Color32::from_rgb(210, 224, 238),
            );
        }

        NodeKind::EditBox { text } => {
            let box_rect = body_rect.shrink2(EguiVec2::new(6.0 * z, 5.0 * z));
            if interactive {
                let mut child_ui = ui.new_child(egui::UiBuilder::new().max_rect(box_rect));
                child_ui.add_sized(
                    box_rect.size(),
                    egui::TextEdit::singleline(text)
                        .font(FontId::monospace(12.0 * z)),
                );
            } else {
                painter.rect_filled(box_rect, 3.0, Color32::from_rgb(24, 30, 38));
                painter.text(
                    Pos2::new(box_rect.left() + 6.0, box_rect.center().y),
                    Align2::LEFT_CENTER,
                    text.as_str(),
                    FontId::monospace(11.5 * z),
                    Color32::WHITE,
                );
            }
        }

        NodeKind::Dropdown { options, selected } => {
            let box_rect = body_rect.shrink2(EguiVec2::new(6.0 * z, 5.0 * z));
            let current = options.get(*selected).cloned().unwrap_or_default();
            if interactive {
                let mut child_ui = ui.new_child(egui::UiBuilder::new().max_rect(box_rect));
                egui::ComboBox::from_id_salt(("dd", node.id))
                    .selected_text(&current)
                    .width(box_rect.width())
                    .show_ui(&mut child_ui, |ui| {
                        for (i, opt) in options.iter().enumerate() {
                            ui.selectable_value(selected, i, opt);
                        }
                    });
            } else {
                painter.rect_filled(box_rect, 3.0, Color32::from_rgb(32, 40, 52));
                painter.text(
                    Pos2::new(box_rect.left() + 6.0, box_rect.center().y),
                    Align2::LEFT_CENTER,
                    &current,
                    FontId::proportional(11.5 * z),
                    Color32::WHITE,
                );
            }
        }

        NodeKind::Label { text, font_size } => {
            painter.text(
                body_rect.center(),
                Align2::CENTER_CENTER,
                text.as_str(),
                FontId::proportional((*font_size * z).max(9.0)),
                Color32::from_rgb(232, 240, 250),
            );
        }

        NodeKind::DisplayWindow { .. } => {
            painter.rect_filled(body_rect, 4.0, Color32::from_rgb(14, 20, 28));
            painter.rect_stroke(body_rect, 4.0, Stroke::new(1.0, Color32::from_rgb(66, 86, 108)), StrokeKind::Outside);
            if let Some(Value::View(cmds)) = node.input_values.first() {
                render_draw_cmds(&painter, body_rect, cmds);
            } else {
                painter.text(
                    body_rect.center(),
                    Align2::CENTER_CENTER,
                    "Connect a View (V) pin",
                    FontId::proportional(11.0 * z),
                    Color32::from_rgb(110, 126, 144),
                );
            }
        }

        NodeKind::TriggerCounter { count, .. } => {
            let reset_rect = Rect::from_min_max(
                Pos2::new(body_rect.right() - 26.0 * z, body_rect.top() + 5.0 * z),
                Pos2::new(body_rect.right() - 6.0 * z, body_rect.bottom() - 5.0 * z),
            );
            let val_rect = Rect::from_min_max(
                Pos2::new(body_rect.left() + 6.0 * z, body_rect.top() + 5.0 * z),
                Pos2::new(reset_rect.left() - 4.0 * z, body_rect.bottom() - 5.0 * z),
            );
            painter.rect_filled(val_rect, 3.0, Color32::from_rgb(18, 24, 32));
            painter.text(
                val_rect.center(),
                Align2::CENTER_CENTER,
                count.to_string(),
                FontId::monospace(13.0 * z),
                Color32::from_rgb(112, 232, 132),
            );
            painter.rect_filled(reset_rect, 3.0, Color32::from_rgb(68, 52, 56));
            painter.text(
                reset_rect.center(),
                Align2::CENTER_CENTER,
                "×",
                FontId::proportional(13.0 * z),
                Color32::WHITE,
            );
            if interactive {
                let resp = ui.allocate_rect(reset_rect, Sense::click());
                if resp.clicked() {
                    *count = 0;
                }
            }
        }

        NodeKind::Pulser {
            interval_ms,
            enabled,
            blink_ms,
            ..
        } => {
            let dot_c = Pos2::new(body_rect.right() - 16.0 * z, body_rect.center().y);
            let dot_col = if *blink_ms > 0.0 {
                Color32::from_rgb(56, 232, 114)
            } else if *enabled {
                Color32::from_rgb(42, 92, 58)
            } else {
                Color32::from_rgb(60, 66, 76)
            };
            painter.circle_filled(dot_c, 6.0 * z, dot_col);
            painter.text(
                Pos2::new(body_rect.left() + 8.0 * z, body_rect.center().y),
                Align2::LEFT_CENTER,
                format!("{:.0} ms  {}", *interval_ms, if *enabled { "RUN" } else { "OFF" }),
                FontId::monospace(11.0 * z),
                Color32::from_rgb(208, 222, 238),
            );
        }

        NodeKind::WatchFloat => {
            let v = node.output_values.first().map(|x| x.as_f64()).unwrap_or(0.0);
            draw_probe_pill(&painter, body_rect, &format!("{:.3}", v), Color32::from_rgb(76, 220, 128), z);
        }
        NodeKind::WatchInt => {
            let v = node.output_values.first().map(|x| x.as_i64()).unwrap_or(0);
            draw_probe_pill(&painter, body_rect, &v.to_string(), Color32::from_rgb(92, 214, 152), z);
        }
        NodeKind::WatchString => {
            let v = node
                .output_values
                .first()
                .map(|x| x.as_string())
                .unwrap_or_default();
            draw_probe_pill(&painter, body_rect, &v, Color32::from_rgb(138, 226, 148), z);
        }
        NodeKind::WatchBool => {
            let b = node.output_values.first().map(|x| x.as_bool()).unwrap_or(false);
            let col = if b {
                Color32::from_rgb(72, 232, 118)
            } else {
                Color32::from_rgb(196, 112, 108)
            };
            draw_probe_pill(&painter, body_rect, if b { "True" } else { "False" }, col, z);
        }

        NodeKind::MapRange {
            in_min,
            in_max,
            out_min,
            out_max,
        } => {
            painter.text(
                body_rect.center(),
                Align2::CENTER_CENTER,
                format!("{:.0}..{:.0} → {:.0}..{:.0}", in_min, in_max, out_min, out_max),
                FontId::monospace(10.0 * z),
                Color32::from_rgb(196, 212, 230),
            );
        }

        NodeKind::Clamp { min, max } => {
            painter.text(
                body_rect.center(),
                Align2::CENTER_CENTER,
                format!("[{:.1}, {:.1}]", min, max),
                FontId::monospace(10.5 * z),
                Color32::from_rgb(196, 212, 230),
            );
        }

        NodeKind::Format { template } => {
            painter.text(
                body_rect.center(),
                Align2::CENTER_CENTER,
                template.as_str(),
                FontId::monospace(10.5 * z),
                Color32::from_rgb(208, 220, 236),
            );
        }

        NodeKind::WirelessSend { channel } => {
            painter.text(
                body_rect.center(),
                Align2::CENTER_CENTER,
                format!("{}  )))", channel),
                FontId::monospace(11.0 * z),
                Color32::from_rgb(112, 224, 152),
            );
        }
        NodeKind::WirelessRecv { channel } => {
            painter.text(
                body_rect.center(),
                Align2::CENTER_CENTER,
                format!("(((  {}", channel),
                FontId::monospace(11.0 * z),
                Color32::from_rgb(112, 224, 152),
            );
        }

        NodeKind::LuaCard {
            code,
            enabled,
            last_error,
            watches,
            ..
        } => {
            let footer_h = 34.0 * z;
            let code_rect = Rect::from_min_max(
                body_rect.min + EguiVec2::new(4.0 * z, 4.0 * z),
                Pos2::new(body_rect.right() - 4.0 * z, body_rect.bottom() - footer_h),
            );
            let footer_rect = Rect::from_min_max(
                Pos2::new(body_rect.left() + 4.0 * z, body_rect.bottom() - footer_h + 2.0 * z),
                body_rect.max - EguiVec2::new(4.0 * z, 4.0 * z),
            );

            if interactive {
                let mut child_ui = ui.new_child(egui::UiBuilder::new().max_rect(code_rect));
                egui::ScrollArea::vertical()
                    .id_salt(("lua_scroll", node.id))
                    .show(&mut child_ui, |ui| {
                        ui.add_sized(
                            code_rect.size(),
                            egui::TextEdit::multiline(code)
                                .code_editor()
                                .font(FontId::monospace((11.0 * z).max(8.5))),
                        );
                    });
            } else {
                painter.rect_filled(code_rect, 3.0, Color32::from_rgb(18, 22, 30));
                painter.text(
                    code_rect.left_top() + EguiVec2::new(6.0, 6.0),
                    Align2::LEFT_TOP,
                    code.lines().take(6).collect::<Vec<_>>().join("\n"),
                    FontId::monospace(9.5 * z),
                    Color32::from_rgb(188, 206, 224),
                );
            }

            // Footer: error OR live watches + ON/OFF toggle
            let has_err = last_error.is_some();
            painter.rect_filled(
                footer_rect,
                3.0,
                if has_err {
                    Color32::from_rgb(64, 22, 24)
                } else {
                    Color32::from_rgb(20, 28, 36)
                },
            );
            let on_btn = Rect::from_min_max(
                Pos2::new(footer_rect.right() - 36.0 * z, footer_rect.top() + 3.0 * z),
                Pos2::new(footer_rect.right() - 3.0 * z, footer_rect.bottom() - 3.0 * z),
            );
            let status_txt = if let Some(err) = last_error {
                err.lines().next().unwrap_or("Lua error").to_string()
            } else if !watches.is_empty() {
                watches
                    .iter()
                    .map(|(k, v)| format!("{}={}", k, v))
                    .collect::<Vec<_>>()
                    .join("  |  ")
            } else {
                "Lua 5.4 — OK".into()
            };
            painter.text(
                Pos2::new(footer_rect.left() + 6.0 * z, footer_rect.center().y),
                Align2::LEFT_CENTER,
                status_txt,
                FontId::monospace((10.0 * z).max(8.0)),
                if has_err {
                    Color32::from_rgb(255, 138, 132)
                } else {
                    Color32::from_rgb(122, 226, 146)
                },
            );
            painter.rect_filled(
                on_btn,
                3.0,
                if *enabled {
                    Color32::from_rgb(42, 152, 82)
                } else {
                    Color32::from_rgb(82, 46, 48)
                },
            );
            painter.text(
                on_btn.center(),
                Align2::CENTER_CENTER,
                if *enabled { "ON" } else { "OFF" },
                FontId::monospace((9.5 * z).max(8.0)),
                Color32::WHITE,
            );
            if interactive {
                let resp = ui.allocate_rect(on_btn, Sense::click());
                if resp.clicked() {
                    *enabled = !*enabled;
                }
            }
        }

        NodeKind::SubModule { module } => {
            let count = module.nodes.len();
            let panel_widgets = module.nodes.iter().filter(|n| n.show_on_panel).count();
            painter.rect_filled(body_rect.shrink(4.0 * z), 4.0, Color32::from_rgb(24, 34, 48));
            painter.text(
                Pos2::new(body_rect.center().x, body_rect.center().y - 8.0 * z),
                Align2::CENTER_CENTER,
                format!("{} nodes", count),
                FontId::proportional(11.5 * z),
                Color32::from_rgb(206, 220, 236),
            );
            painter.text(
                Pos2::new(body_rect.center().x, body_rect.center().y + 10.0 * z),
                Align2::CENTER_CENTER,
                if panel_widgets > 0 {
                    format!("{} panel widgets · dbl-click", panel_widgets)
                } else {
                    "Double-click to open".into()
                },
                FontId::proportional(9.5 * z),
                Color32::from_rgb(130, 156, 184),
            );
        }

        NodeKind::ModuleIn { port_name, .. } => {
            painter.text(
                body_rect.center(),
                Align2::CENTER_CENTER,
                format!("IN: {}", port_name),
                FontId::monospace(11.0 * z),
                Color32::from_rgb(142, 224, 166),
            );
        }
        NodeKind::ModuleOut { port_name, .. } => {
            painter.text(
                body_rect.center(),
                Align2::CENTER_CENTER,
                format!("OUT: {}", port_name),
                FontId::monospace(11.0 * z),
                Color32::from_rgb(236, 206, 114),
            );
        }

        NodeKind::Add => draw_op_symbol(&painter, body_rect, "+", z),
        NodeKind::Sub => draw_op_symbol(&painter, body_rect, "−", z),
        NodeKind::Mul => draw_op_symbol(&painter, body_rect, "×", z),
        NodeKind::Div => draw_op_symbol(&painter, body_rect, "÷", z),
        NodeKind::Abs => draw_op_symbol(&painter, body_rect, "|x|", z),
        NodeKind::Selector => draw_op_symbol(&painter, body_rect, "MUX", z),

        // ── Audio / DSP Widgets ──
        NodeKind::AudioOsc {
            waveform,
            freq,
            gain,
        } => {
            draw_wave_picker(ui, &painter, body_rect, waveform, interactive, z);
            painter.text(
                Pos2::new(body_rect.center().x, body_rect.bottom() - 12.0 * z),
                Align2::CENTER_CENTER,
                format!("{:.1} Hz · {:.2}", *freq, *gain),
                FontId::monospace(10.0 * z),
                Color32::from_rgb(138, 198, 255),
            );
        }
        NodeKind::AudioLfo {
            waveform,
            rate_hz,
            depth,
            ..
        } => {
            draw_wave_picker(ui, &painter, body_rect, waveform, interactive, z);
            painter.text(
                Pos2::new(body_rect.center().x, body_rect.bottom() - 12.0 * z),
                Align2::CENTER_CENTER,
                format!("{:.2} Hz · ±{:.0}", *rate_hz, *depth),
                FontId::monospace(10.0 * z),
                Color32::from_rgb(132, 224, 182),
            );
        }
        NodeKind::AudioFilter {
            mode,
            cutoff_hz,
            resonance,
        } => {
            let btn_row = Rect::from_min_max(
                Pos2::new(body_rect.left() + 6.0 * z, body_rect.top() + 6.0 * z),
                Pos2::new(body_rect.right() - 6.0 * z, body_rect.top() + 26.0 * z),
            );
            let w = btn_row.width() / FilterMode::ALL.len() as f32;
            for (i, &fm) in FilterMode::ALL.iter().enumerate() {
                let r = Rect::from_min_max(
                    Pos2::new(btn_row.left() + i as f32 * w + 1.5, btn_row.top()),
                    Pos2::new(btn_row.left() + (i + 1) as f32 * w - 1.5, btn_row.bottom()),
                );
                let active = *mode == fm;
                painter.rect_filled(
                    r,
                    3.0,
                    if active {
                        Color32::from_rgb(52, 138, 226)
                    } else {
                        Color32::from_rgb(38, 46, 58)
                    },
                );
                painter.text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    fm.label(),
                    FontId::monospace(9.5 * z),
                    Color32::WHITE,
                );
                if interactive && ui.allocate_rect(r, Sense::click()).clicked() {
                    *mode = fm;
                }
            }
            painter.text(
                Pos2::new(body_rect.center().x, body_rect.bottom() - 12.0 * z),
                Align2::CENTER_CENTER,
                format!("{:.0} Hz · Q {:.2}", *cutoff_hz, *resonance),
                FontId::monospace(10.0 * z),
                Color32::from_rgb(138, 198, 255),
            );
        }
        NodeKind::AudioGain { gain } => {
            painter.text(
                body_rect.center(),
                Align2::CENTER_CENTER,
                format!("× {:.2}", *gain),
                FontId::monospace(12.5 * z),
                Color32::from_rgb(138, 198, 255),
            );
        }
        NodeKind::AudioMixer => {
            painter.text(
                body_rect.center(),
                Align2::CENTER_CENTER,
                "4→1 MIX",
                FontId::monospace(11.5 * z),
                Color32::from_rgb(138, 198, 255),
            );
        }
        NodeKind::AudioDelay {
            delay_ms,
            feedback,
            mix,
        } => {
            painter.text(
                Pos2::new(body_rect.center().x, body_rect.center().y - 10.0 * z),
                Align2::CENTER_CENTER,
                format!("{:.0} ms", *delay_ms),
                FontId::monospace(11.0 * z),
                Color32::from_rgb(138, 198, 255),
            );
            painter.text(
                Pos2::new(body_rect.center().x, body_rect.center().y + 10.0 * z),
                Align2::CENTER_CENTER,
                format!("fb {:.0}% · mix {:.0}%", *feedback * 100.0, *mix * 100.0),
                FontId::monospace(9.5 * z),
                Color32::from_rgb(186, 206, 228),
            );
        }
        NodeKind::AudioScope => {
            let screen = body_rect.shrink2(EguiVec2::new(5.0 * z, 5.0 * z));
            painter.rect_filled(screen, 4.0, Color32::from_rgb(10, 18, 16));
            painter.rect_stroke(
                screen,
                4.0,
                Stroke::new(1.0, Color32::from_rgb(46, 98, 86)),
                StrokeKind::Outside,
            );
            // Oscilloscope graticule
            let grid_c = Color32::from_rgb(22, 46, 40);
            for i in 1..4 {
                let gy = screen.top() + screen.height() * (i as f32 / 4.0);
                painter.line_segment(
                    [Pos2::new(screen.left(), gy), Pos2::new(screen.right(), gy)],
                    Stroke::new(1.0, grid_c),
                );
            }
            for i in 1..8 {
                let gx = screen.left() + screen.width() * (i as f32 / 8.0);
                painter.line_segment(
                    [Pos2::new(gx, screen.top()), Pos2::new(gx, screen.bottom())],
                    Stroke::new(1.0, grid_c),
                );
            }
            // Center 0V axis
            painter.line_segment(
                [
                    Pos2::new(screen.left(), screen.center().y),
                    Pos2::new(screen.right(), screen.center().y),
                ],
                Stroke::new(1.0, Color32::from_rgb(38, 78, 66)),
            );

            if let Some(samples) = audio.scopes.get(&node.id) {
                if samples.len() >= 2 {
                    let mut pts = Vec::with_capacity(samples.len());
                    let max_i = (samples.len() - 1) as f32;
                    let mid_y = screen.center().y;
                    let amp_h = screen.height() * 0.44;
                    let mut pk = 0.0f32;
                    for (i, &s) in samples.iter().enumerate() {
                        pk = pk.max(s.abs());
                        let x = screen.left() + (i as f32 / max_i) * screen.width();
                        let y = mid_y - s.clamp(-1.1, 1.1) * amp_h;
                        pts.push(Pos2::new(x, y));
                    }
                    painter.add(Shape::line(
                        pts,
                        Stroke::new((1.9 * z).max(1.2), Color32::from_rgb(64, 244, 142)),
                    ));
                    painter.text(
                        Pos2::new(screen.right() - 6.0 * z, screen.top() + 9.0 * z),
                        Align2::RIGHT_CENTER,
                        format!("pk {:.2}", pk),
                        FontId::monospace((9.0 * z).max(7.5)),
                        Color32::from_rgb(104, 212, 152),
                    );
                }
            } else {
                painter.text(
                    screen.center(),
                    Align2::CENTER_CENTER,
                    "Connect Blue (~) Audio",
                    FontId::proportional(10.5 * z),
                    Color32::from_rgb(86, 128, 114),
                );
            }
        }
        NodeKind::AudioOut { gain, muted } => {
            let (pk_l, pk_r) = audio.peaks.get(&node.id).copied().unwrap_or((0.0, 0.0));
            let btn_rect = Rect::from_min_max(
                Pos2::new(body_rect.left() + 8.0 * z, body_rect.top() + 6.0 * z),
                Pos2::new(body_rect.right() - 8.0 * z, body_rect.top() + 28.0 * z),
            );
            painter.rect_filled(
                btn_rect,
                4.0,
                if *muted {
                    Color32::from_rgb(138, 46, 48)
                } else {
                    Color32::from_rgb(42, 148, 86)
                },
            );
            painter.text(
                btn_rect.center(),
                Align2::CENTER_CENTER,
                if *muted { "MUTED (Click)" } else { "SOUND ON" },
                FontId::monospace(10.5 * z),
                Color32::WHITE,
            );
            if interactive && ui.allocate_rect(btn_rect, Sense::click()).clicked() {
                *muted = !*muted;
            }

            // Stereo L / R Peak Meters
            for (row, (lbl, pk)) in [("L", pk_l), ("R", pk_r)].into_iter().enumerate() {
                let y = btn_rect.bottom() + 8.0 * z + row as f32 * 14.0 * z;
                let track = Rect::from_min_max(
                    Pos2::new(body_rect.left() + 22.0 * z, y),
                    Pos2::new(body_rect.right() - 8.0 * z, y + 9.0 * z),
                );
                painter.text(
                    Pos2::new(body_rect.left() + 12.0 * z, track.center().y),
                    Align2::CENTER_CENTER,
                    lbl,
                    FontId::monospace(9.0 * z),
                    Color32::from_rgb(180, 198, 218),
                );
                painter.rect_filled(track, 2.0, Color32::from_rgb(18, 24, 32));
                let fill_w = track.width() * pk.clamp(0.0, 1.0);
                if fill_w > 0.5 {
                    let fill = Rect::from_min_size(track.min, EguiVec2::new(fill_w, track.height()));
                    let col = if pk > 0.85 {
                        Color32::from_rgb(238, 88, 72)
                    } else if pk > 0.6 {
                        Color32::from_rgb(242, 202, 64)
                    } else {
                        Color32::from_rgb(56, 214, 114)
                    };
                    painter.rect_filled(fill, 2.0, col);
                }
            }
            painter.text(
                Pos2::new(body_rect.center().x, body_rect.bottom() - 6.0 * z),
                Align2::CENTER_CENTER,
                format!("vol {:.0}%", *gain * 100.0),
                FontId::monospace(9.0 * z),
                Color32::from_rgb(170, 190, 212),
            );
        }

        NodeKind::AudioSpectrum => {
            let screen = body_rect.shrink2(EguiVec2::new(5.0 * z, 5.0 * z));
            painter.rect_filled(screen, 4.0, Color32::from_rgb(12, 16, 24));
            painter.rect_stroke(
                screen,
                4.0,
                Stroke::new(1.0, Color32::from_rgb(56, 82, 114)),
                StrokeKind::Outside,
            );
            let plot = Rect::from_min_max(
                screen.min + EguiVec2::new(4.0, 4.0),
                Pos2::new(screen.right() - 4.0, screen.bottom() - 14.0 * z),
            );
            // Horizontal dB lines
            for i in 1..4 {
                let gy = plot.top() + plot.height() * (i as f32 / 4.0);
                painter.line_segment(
                    [Pos2::new(plot.left(), gy), Pos2::new(plot.right(), gy)],
                    Stroke::new(1.0, Color32::from_rgb(24, 34, 48)),
                );
            }
            if let Some(bars) = audio.spectra.get(&node.id) {
                if !bars.is_empty() {
                    let bw = plot.width() / bars.len() as f32;
                    for (i, &val) in bars.iter().enumerate() {
                        let bh = (val.clamp(0.0, 1.0) * plot.height()).max(1.0);
                        let bx = plot.left() + i as f32 * bw;
                        let r = Rect::from_min_max(
                            Pos2::new(bx + 0.6, plot.bottom() - bh),
                            Pos2::new(bx + bw - 0.6, plot.bottom()),
                        );
                        let col = if val > 0.82 {
                            Color32::from_rgb(242, 92, 74)
                        } else if val > 0.55 {
                            Color32::from_rgb(240, 204, 68)
                        } else {
                            Color32::from_rgb(54, 212, 162)
                        };
                        painter.rect_filled(r, 1.0, col);
                    }
                }
            } else {
                painter.text(
                    plot.center(),
                    Align2::CENTER_CENTER,
                    "Connect Blue (~) Audio",
                    FontId::proportional(10.0 * z),
                    Color32::from_rgb(92, 116, 144),
                );
            }
            // Frequency scale labels
            for (frac, lbl) in [(0.05, "60"), (0.28, "250"), (0.52, "1k"), (0.76, "4k"), (0.94, "12k")] {
                painter.text(
                    Pos2::new(plot.left() + plot.width() * frac, screen.bottom() - 7.0 * z),
                    Align2::CENTER_CENTER,
                    lbl,
                    FontId::monospace((8.0 * z).max(6.5)),
                    Color32::from_rgb(130, 154, 180),
                );
            }
        }

        NodeKind::AudioIn { gain, enabled } => {
            let pk = audio.input_peaks.get(&node.id).copied().unwrap_or(0.0);
            let btn = Rect::from_min_max(
                Pos2::new(body_rect.left() + 8.0 * z, body_rect.top() + 6.0 * z),
                Pos2::new(body_rect.right() - 8.0 * z, body_rect.top() + 28.0 * z),
            );
            painter.rect_filled(
                btn,
                4.0,
                if *enabled {
                    Color32::from_rgb(206, 68, 62)
                } else {
                    Color32::from_rgb(48, 56, 68)
                },
            );
            painter.text(
                btn.center(),
                Align2::CENTER_CENTER,
                if *enabled { "MIC LIVE" } else { "MIC OFF" },
                FontId::monospace(10.0 * z),
                Color32::WHITE,
            );
            if interactive && ui.allocate_rect(btn, Sense::click()).clicked() {
                *enabled = !*enabled;
            }
            let meter = Rect::from_min_max(
                Pos2::new(body_rect.left() + 8.0 * z, btn.bottom() + 8.0 * z),
                Pos2::new(body_rect.right() - 8.0 * z, btn.bottom() + 18.0 * z),
            );
            painter.rect_filled(meter, 2.0, Color32::from_rgb(18, 24, 32));
            let fw = meter.width() * pk.clamp(0.0, 1.0);
            if fw > 0.5 {
                painter.rect_filled(
                    Rect::from_min_size(meter.min, EguiVec2::new(fw, meter.height())),
                    2.0,
                    Color32::from_rgb(66, 224, 128),
                );
            }
            painter.text(
                Pos2::new(body_rect.center().x, body_rect.bottom() - 7.0 * z),
                Align2::CENTER_CENTER,
                format!("gain {:.1}x", *gain),
                FontId::monospace(9.0 * z),
                Color32::from_rgb(172, 192, 214),
            );
        }

        NodeKind::MidiKeyboard {
            octave,
            pc_keys_enabled,
            held_notes,
            last_note,
        } => {
            // Top bar: Octave -/+, PC Keys toggle, held note badges
            let top_h = 22.0 * z;
            let bar = Rect::from_min_max(
                body_rect.min + EguiVec2::new(6.0 * z, 4.0 * z),
                Pos2::new(body_rect.right() - 6.0 * z, body_rect.top() + top_h),
            );
            let oct_dn = Rect::from_min_size(bar.min, EguiVec2::new(22.0 * z, bar.height()));
            let oct_up = Rect::from_min_size(
                Pos2::new(oct_dn.right() + 36.0 * z, bar.top()),
                EguiVec2::new(22.0 * z, bar.height()),
            );
            painter.rect_filled(oct_dn, 3.0, Color32::from_rgb(46, 56, 70));
            painter.text(oct_dn.center(), Align2::CENTER_CENTER, "-", FontId::monospace(11.0 * z), Color32::WHITE);
            painter.text(
                Pos2::new(oct_dn.right() + 18.0 * z, bar.center().y),
                Align2::CENTER_CENTER,
                format!("C{}", *octave),
                FontId::monospace(10.0 * z),
                Color32::from_rgb(232, 240, 250),
            );
            painter.rect_filled(oct_up, 3.0, Color32::from_rgb(46, 56, 70));
            painter.text(oct_up.center(), Align2::CENTER_CENTER, "+", FontId::monospace(11.0 * z), Color32::WHITE);

            let pc_btn = Rect::from_min_size(
                Pos2::new(oct_up.right() + 8.0 * z, bar.top()),
                EguiVec2::new(62.0 * z, bar.height()),
            );
            painter.rect_filled(
                pc_btn,
                3.0,
                if *pc_keys_enabled {
                    Color32::from_rgb(186, 56, 62)
                } else {
                    Color32::from_rgb(46, 54, 66)
                },
            );
            painter.text(
                pc_btn.center(),
                Align2::CENTER_CENTER,
                if *pc_keys_enabled { "PC KEYS" } else { "MOUSE" },
                FontId::monospace((8.5 * z).max(7.0)),
                Color32::WHITE,
            );

            if interactive {
                if ui.allocate_rect(oct_dn, Sense::click()).clicked() {
                    *octave = (*octave - 1).clamp(1, 6);
                }
                if ui.allocate_rect(oct_up, Sense::click()).clicked() {
                    *octave = (*octave + 1).clamp(1, 6);
                }
                if ui.allocate_rect(pc_btn, Sense::click()).clicked() {
                    *pc_keys_enabled = !*pc_keys_enabled;
                }
            }

            // Collect live PC keyboard keys when enabled & not typing in a text box
            let mut active_notes: Vec<u8> = Vec::new();
            let base_midi = ((*octave + 1) * 12).clamp(12, 96) as u8;
            if interactive && *pc_keys_enabled && !ui.ctx().wants_keyboard_input() {
                ui.input(|i| {
                    if i.key_pressed(egui::Key::Z) {
                        *octave = (*octave - 1).clamp(1, 6);
                    }
                    if i.key_pressed(egui::Key::X) {
                        *octave = (*octave + 1).clamp(1, 6);
                    }
                    let keymap: &[(egui::Key, u8)] = &[
                        (egui::Key::A, 0),  // C
                        (egui::Key::W, 1),  // C#
                        (egui::Key::S, 2),  // D
                        (egui::Key::E, 3),  // D#
                        (egui::Key::D, 4),  // E
                        (egui::Key::F, 5),  // F
                        (egui::Key::T, 6),  // F#
                        (egui::Key::G, 7),  // G
                        (egui::Key::Y, 8),  // G#
                        (egui::Key::H, 9),  // A
                        (egui::Key::U, 10), // A#
                        (egui::Key::J, 11), // B
                        (egui::Key::K, 12), // C+1
                        (egui::Key::O, 13), // C#+1
                        (egui::Key::L, 14), // D+1
                        (egui::Key::P, 15), // D#+1
                    ];
                    for &(k, semi) in keymap {
                        if i.key_down(k) {
                            let n = base_midi.saturating_add(semi);
                            if !active_notes.contains(&n) {
                                active_notes.push(n);
                            }
                        }
                    }
                });
            }

            // Piano keyboard area (14 white keys = 2 full octaves!)
            let kbd_rect = Rect::from_min_max(
                Pos2::new(body_rect.left() + 6.0 * z, bar.bottom() + 4.0 * z),
                body_rect.max - EguiVec2::new(6.0 * z, 5.0 * z),
            );
            let white_offsets: [u8; 14] = [0, 2, 4, 5, 7, 9, 11, 12, 14, 16, 17, 19, 21, 23];
            let black_specs: [(f32, u8); 10] = [
                (0.66, 1),
                (1.66, 3),
                (3.66, 6),
                (4.66, 8),
                (5.66, 10),
                (7.66, 13),
                (8.66, 15),
                (10.66, 18),
                (11.66, 20),
                (12.66, 22),
            ];
            let ww = kbd_rect.width() / white_offsets.len() as f32;
            let bw = ww * 0.64;
            let bh = kbd_rect.height() * 0.60;

            let pointer_down = interactive && ui.input(|i| i.pointer.primary_down());
            let pointer_pos = ui.input(|i| i.pointer.interact_pos());
            let mut mouse_hit_note: Option<u8> = None;

            if interactive {
                let _ = ui.allocate_rect(kbd_rect, Sense::click_and_drag());
                if pointer_down {
                    if let Some(pp) = pointer_pos {
                        if kbd_rect.contains(pp) {
                            // Check black keys first (they sit on top of white keys)
                            for &(slot, semi) in &black_specs {
                                let br = Rect::from_min_size(
                                    Pos2::new(kbd_rect.left() + slot * ww, kbd_rect.top()),
                                    EguiVec2::new(bw, bh),
                                );
                                if br.contains(pp) {
                                    mouse_hit_note = Some(base_midi.saturating_add(semi));
                                    break;
                                }
                            }
                            if mouse_hit_note.is_none() {
                                let idx = (((pp.x - kbd_rect.left()) / ww).floor() as usize)
                                    .min(white_offsets.len() - 1);
                                mouse_hit_note = Some(base_midi.saturating_add(white_offsets[idx]));
                            }
                        }
                    }
                }
            }
            if let Some(mn) = mouse_hit_note {
                if !active_notes.contains(&mn) {
                    active_notes.push(mn);
                }
            }

            *held_notes = active_notes;
            if let Some(&last) = held_notes.last() {
                *last_note = Some(last);
            }

            // Show active notes on right of top bar
            let note_str = if held_notes.is_empty() {
                "Hold keys or click piano".into()
            } else {
                held_notes
                    .iter()
                    .take(4)
                    .map(|&n| midi_note_name(n))
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            painter.text(
                Pos2::new(bar.right(), bar.center().y),
                Align2::RIGHT_CENTER,
                note_str,
                FontId::monospace((9.0 * z).max(7.5)),
                if held_notes.is_empty() {
                    Color32::from_rgb(138, 152, 170)
                } else {
                    Color32::from_rgb(246, 118, 114)
                },
            );

            // Draw white keys
            for (i, &semi) in white_offsets.iter().enumerate() {
                let n = base_midi.saturating_add(semi);
                let pressed = held_notes.contains(&n);
                let kr = Rect::from_min_size(
                    Pos2::new(kbd_rect.left() + i as f32 * ww, kbd_rect.top()),
                    EguiVec2::new(ww - 1.0, kbd_rect.height()),
                );
                painter.rect_filled(
                    kr,
                    2.0,
                    if pressed {
                        Color32::from_rgb(236, 98, 96)
                    } else {
                        Color32::from_rgb(232, 238, 244)
                    },
                );
                painter.rect_stroke(
                    kr,
                    2.0,
                    Stroke::new(1.0, Color32::from_rgb(56, 66, 78)),
                    StrokeKind::Inside,
                );
            }
            // Draw black keys
            for &(slot, semi) in &black_specs {
                let n = base_midi.saturating_add(semi);
                let pressed = held_notes.contains(&n);
                let kr = Rect::from_min_size(
                    Pos2::new(kbd_rect.left() + slot * ww, kbd_rect.top()),
                    EguiVec2::new(bw, bh),
                );
                painter.rect_filled(
                    kr,
                    2.0,
                    if pressed {
                        Color32::from_rgb(220, 62, 68)
                    } else {
                        Color32::from_rgb(22, 26, 34)
                    },
                );
            }
        }

        NodeKind::PolyOsc {
            waveform,
            semitones,
            detune_cents,
            ..
        } => {
            draw_wave_picker(ui, &painter, body_rect, waveform, interactive, z);
            painter.text(
                Pos2::new(body_rect.center().x, body_rect.bottom() - 16.0 * z),
                Align2::CENTER_CENTER,
                format!("8v · {:+.0}st {:+.0}c", *semitones, *detune_cents),
                FontId::monospace(9.5 * z),
                Color32::from_rgb(234, 240, 248),
            );
        }

        NodeKind::PolyFilter {
            mode,
            cutoff_hz,
            resonance,
            ..
        } => {
            let btn_row = Rect::from_min_max(
                Pos2::new(body_rect.left() + 6.0 * z, body_rect.top() + 6.0 * z),
                Pos2::new(body_rect.right() - 6.0 * z, body_rect.top() + 26.0 * z),
            );
            let w = btn_row.width() / FilterMode::ALL.len() as f32;
            for (i, &fm) in FilterMode::ALL.iter().enumerate() {
                let r = Rect::from_min_max(
                    Pos2::new(btn_row.left() + i as f32 * w + 1.5, btn_row.top()),
                    Pos2::new(btn_row.left() + (i + 1) as f32 * w - 1.5, btn_row.bottom()),
                );
                let active = *mode == fm;
                painter.rect_filled(
                    r,
                    3.0,
                    if active {
                        Color32::from_rgb(200, 214, 232)
                    } else {
                        Color32::from_rgb(42, 50, 62)
                    },
                );
                painter.text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    fm.label(),
                    FontId::monospace(9.5 * z),
                    if active { Color32::BLACK } else { Color32::WHITE },
                );
                if interactive && ui.allocate_rect(r, Sense::click()).clicked() {
                    *mode = fm;
                }
            }
            painter.text(
                Pos2::new(body_rect.center().x, body_rect.bottom() - 16.0 * z),
                Align2::CENTER_CENTER,
                format!("8v · {:.0}Hz · Q{:.2}", *cutoff_hz, *resonance),
                FontId::monospace(9.5 * z),
                Color32::from_rgb(232, 238, 246),
            );
        }

        NodeKind::PolyAdsr {
            attack_ms,
            decay_ms,
            sustain,
            release_ms,
        } => {
            let plot = Rect::from_min_max(
                body_rect.min + EguiVec2::new(8.0 * z, 6.0 * z),
                Pos2::new(body_rect.right() - 8.0 * z, body_rect.bottom() - 18.0 * z),
            );
            painter.rect_filled(plot, 4.0, Color32::from_rgb(14, 20, 28));
            painter.rect_stroke(
                plot,
                4.0,
                Stroke::new(1.0, Color32::from_rgb(64, 84, 108)),
                StrokeKind::Outside,
            );
            let a_w = (*attack_ms as f32 / 1200.0).clamp(0.06, 0.28) * plot.width();
            let d_w = (*decay_ms as f32 / 1800.0).clamp(0.08, 0.28) * plot.width();
            let r_w = (*release_ms as f32 / 2500.0).clamp(0.08, 0.30) * plot.width();
            let s_y = plot.bottom() - 4.0 - (*sustain as f32).clamp(0.0, 1.0) * (plot.height() - 10.0);
            let p0 = Pos2::new(plot.left() + 4.0, plot.bottom() - 4.0);
            let p1 = Pos2::new(p0.x + a_w, plot.top() + 6.0);
            let p2 = Pos2::new(p1.x + d_w, s_y);
            let p3 = Pos2::new((plot.right() - 4.0 - r_w).max(p2.x + 12.0), s_y);
            let p4 = Pos2::new(plot.right() - 4.0, plot.bottom() - 4.0);
            painter.add(Shape::line(
                vec![p0, p1, p2, p3, p4],
                Stroke::new(2.2 * z, Color32::from_rgb(112, 224, 255)),
            ));
            for pt in [p1, p2, p3] {
                painter.circle_filled(pt, 3.0 * z, Color32::from_rgb(246, 208, 76));
            }
            painter.text(
                Pos2::new(body_rect.center().x, body_rect.bottom() - 8.0 * z),
                Align2::CENTER_CENTER,
                format!(
                    "A:{:.0} D:{:.0} S:{:.0}% R:{:.0}",
                    *attack_ms,
                    *decay_ms,
                    *sustain * 100.0,
                    *release_ms
                ),
                FontId::monospace((8.5 * z).max(7.0)),
                Color32::from_rgb(198, 214, 232),
            );
        }

        NodeKind::PolyCombiner { .. } => {
            let voices = audio.active_voices.get(&node.id).copied().unwrap_or(0);
            painter.text(
                Pos2::new(body_rect.center().x, body_rect.center().y - 7.0 * z),
                Align2::CENTER_CENTER,
                "W -> B",
                FontId::monospace(11.5 * z),
                Color32::from_rgb(138, 198, 255),
            );
            painter.text(
                Pos2::new(body_rect.center().x, body_rect.center().y + 9.0 * z),
                Align2::CENTER_CENTER,
                format!("{}/8 voices", voices),
                FontId::monospace(9.5 * z),
                if voices > 0 {
                    Color32::from_rgb(76, 234, 134)
                } else {
                    Color32::from_rgb(142, 158, 178)
                },
            );
        }

        // ── Hardware & Network I/O Widgets ──
        NodeKind::SerialPort {
            port_name,
            baud_rate,
            open,
            hex_mode,
            connected,
            last_error,
        } => {
            let inner = body_rect.shrink2(EguiVec2::new(6.0 * z, 4.0 * z));
            if interactive {
                let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(inner));
                cui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        // Port selector dropdown + manual edit
                        egui::ComboBox::from_id_salt(("ser_port", node.id))
                            .selected_text(port_name.as_str())
                            .width((inner.width() * 0.56).max(60.0))
                            .show_ui(ui, |ui| {
                                if serial_ports.is_empty() {
                                    ui.label("(no serial ports detected)");
                                } else {
                                    for p in serial_ports {
                                        ui.selectable_value(port_name, p.clone(), p);
                                    }
                                }
                            });
                        egui::ComboBox::from_id_salt(("ser_baud", node.id))
                            .selected_text(baud_rate.to_string())
                            .width((inner.width() * 0.36).max(48.0))
                            .show_ui(ui, |ui| {
                                for b in [9600u32, 19200, 38400, 57600, 115200, 230400] {
                                    ui.selectable_value(baud_rate, b, b.to_string());
                                }
                            });
                    });
                    ui.add_space(3.0);
                    ui.horizontal(|ui| {
                        let open_btn = egui::Button::new(
                            egui::RichText::new(if *open { "CLOSE" } else { "OPEN" })
                                .color(Color32::WHITE)
                                .size(10.5 * z),
                        )
                        .fill(if *connected {
                            Color32::from_rgb(42, 154, 84)
                        } else if *open {
                            Color32::from_rgb(176, 126, 38)
                        } else {
                            Color32::from_rgb(56, 66, 80)
                        });
                        if ui.add(open_btn).clicked() {
                            *open = !*open;
                        }
                        if ui
                            .selectable_label(*hex_mode, if *hex_mode { "HEX" } else { "ASCII" })
                            .clicked()
                        {
                            *hex_mode = !*hex_mode;
                        }
                        let st_col = if *connected {
                            Color32::from_rgb(72, 230, 122)
                        } else if *open {
                            Color32::from_rgb(242, 194, 68)
                        } else {
                            Color32::from_rgb(126, 138, 156)
                        };
                        ui.colored_label(
                            st_col,
                            if *connected {
                                "OPEN"
                            } else if *open {
                                "WAIT"
                            } else {
                                "IDLE"
                            },
                        );
                    });
                    if let Some(err) = last_error {
                        ui.small(
                            egui::RichText::new(err.as_str())
                                .color(Color32::from_rgb(246, 124, 118))
                                .size((9.0 * z).max(7.5)),
                        );
                    }
                });
            } else {
                painter.text(
                    inner.center(),
                    Align2::CENTER_CENTER,
                    format!("{} @ {}", port_name, baud_rate),
                    FontId::monospace(10.5 * z),
                    Color32::WHITE,
                );
            }
        }

        NodeKind::TcpClient {
            host,
            port,
            open,
            hex_mode,
            connected,
            last_error,
        } => {
            let inner = body_rect.shrink2(EguiVec2::new(6.0 * z, 4.0 * z));
            if interactive {
                let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(inner));
                cui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(host)
                                .desired_width((inner.width() * 0.62).max(60.0))
                                .font(FontId::monospace((10.5 * z).max(8.5))),
                        );
                        let mut port_s = port.to_string();
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut port_s)
                                    .desired_width((inner.width() * 0.28).max(38.0))
                                    .font(FontId::monospace((10.5 * z).max(8.5))),
                            )
                            .changed()
                        {
                            if let Ok(p) = port_s.trim().parse::<u16>() {
                                *port = p;
                            }
                        }
                    });
                    ui.add_space(3.0);
                    ui.horizontal(|ui| {
                        let btn = egui::Button::new(
                            egui::RichText::new(if *open { "DISC" } else { "CONN" })
                                .color(Color32::WHITE)
                                .size(10.5 * z),
                        )
                        .fill(if *connected {
                            Color32::from_rgb(42, 154, 84)
                        } else if *open {
                            Color32::from_rgb(176, 126, 38)
                        } else {
                            Color32::from_rgb(56, 66, 80)
                        });
                        if ui.add(btn).clicked() {
                            *open = !*open;
                        }
                        if ui
                            .selectable_label(*hex_mode, if *hex_mode { "HEX" } else { "ASCII" })
                            .clicked()
                        {
                            *hex_mode = !*hex_mode;
                        }
                        let st_col = if *connected {
                            Color32::from_rgb(72, 230, 122)
                        } else if *open {
                            Color32::from_rgb(242, 194, 68)
                        } else {
                            Color32::from_rgb(126, 138, 156)
                        };
                        ui.colored_label(
                            st_col,
                            if *connected {
                                "LINK"
                            } else if *open {
                                "TRY"
                            } else {
                                "OFF"
                            },
                        );
                    });
                    if let Some(err) = last_error {
                        ui.small(
                            egui::RichText::new(err.as_str())
                                .color(Color32::from_rgb(246, 124, 118))
                                .size((9.0 * z).max(7.5)),
                        );
                    }
                });
            } else {
                painter.text(
                    inner.center(),
                    Align2::CENTER_CENTER,
                    format!("{}:{}", host, port),
                    FontId::monospace(10.5 * z),
                    Color32::WHITE,
                );
            }
        }

        NodeKind::TcpServer {
            port,
            listening,
            hex_mode,
            echo_mode,
            clients,
            last_error,
        } => {
            let inner = body_rect.shrink2(EguiVec2::new(6.0 * z, 4.0 * z));
            if interactive {
                let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(inner));
                cui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label("Port:");
                        let mut port_s = port.to_string();
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut port_s)
                                    .desired_width(54.0)
                                    .font(FontId::monospace((10.5 * z).max(8.5))),
                            )
                            .changed()
                        {
                            if let Ok(p) = port_s.trim().parse::<u16>() {
                                *port = p;
                            }
                        }
                        ui.colored_label(
                            if *clients > 0 {
                                Color32::from_rgb(72, 230, 122)
                            } else {
                                Color32::from_rgb(142, 158, 178)
                            },
                            format!("{} cli", *clients),
                        );
                    });
                    ui.add_space(3.0);
                    ui.horizontal(|ui| {
                        let btn = egui::Button::new(
                            egui::RichText::new(if *listening { "STOP" } else { "LISTEN" })
                                .color(Color32::WHITE)
                                .size(10.0 * z),
                        )
                        .fill(if *listening {
                            Color32::from_rgb(42, 148, 96)
                        } else {
                            Color32::from_rgb(56, 66, 80)
                        });
                        if ui.add(btn).clicked() {
                            *listening = !*listening;
                        }
                        if ui
                            .selectable_label(*hex_mode, if *hex_mode { "HEX" } else { "ASC" })
                            .clicked()
                        {
                            *hex_mode = !*hex_mode;
                        }
                        if ui.selectable_label(*echo_mode, "ECHO").clicked() {
                            *echo_mode = !*echo_mode;
                        }
                    });
                    if let Some(err) = last_error {
                        ui.small(
                            egui::RichText::new(err.as_str())
                                .color(Color32::from_rgb(246, 124, 118))
                                .size((9.0 * z).max(7.5)),
                        );
                    }
                });
            }
        }

        NodeKind::HexLog { lines, .. } => {
            let term = Rect::from_min_max(
                body_rect.min + EguiVec2::new(6.0 * z, 4.0 * z),
                Pos2::new(body_rect.right() - 6.0 * z, body_rect.bottom() - 24.0 * z),
            );
            painter.rect_filled(term, 4.0, Color32::from_rgb(12, 16, 22));
            painter.rect_stroke(
                term,
                4.0,
                Stroke::new(1.0, Color32::from_rgb(48, 66, 86)),
                StrokeKind::Outside,
            );
            let line_h = (13.0 * z).max(10.0);
            let max_vis = ((term.height() - 6.0) / line_h).floor().max(1.0) as usize;
            let start = lines.len().saturating_sub(max_vis);
            for (idx, line) in lines[start..].iter().enumerate() {
                let col = if line.starts_with("TX") {
                    Color32::from_rgb(104, 198, 255)
                } else if line.starts_with("RX") {
                    Color32::from_rgb(84, 232, 134)
                } else {
                    Color32::from_rgb(196, 208, 222)
                };
                painter.text(
                    Pos2::new(term.left() + 6.0, term.top() + 4.0 + idx as f32 * line_h),
                    Align2::LEFT_TOP,
                    line,
                    FontId::monospace((9.8 * z).max(7.5)),
                    col,
                );
            }
            if lines.is_empty() {
                painter.text(
                    term.center(),
                    Align2::CENTER_CENTER,
                    "Waiting for TX/RX traffic...",
                    FontId::monospace((9.5 * z).max(7.5)),
                    Color32::from_rgb(94, 110, 128),
                );
            }

            let clr_rect = Rect::from_min_max(
                Pos2::new(body_rect.right() - 52.0 * z, body_rect.bottom() - 20.0 * z),
                Pos2::new(body_rect.right() - 6.0 * z, body_rect.bottom() - 4.0 * z),
            );
            painter.text(
                Pos2::new(body_rect.left() + 8.0 * z, clr_rect.center().y),
                Align2::LEFT_CENTER,
                format!("{} lines", lines.len()),
                FontId::monospace((9.0 * z).max(7.5)),
                Color32::from_rgb(142, 160, 180),
            );
            painter.rect_filled(clr_rect, 3.0, Color32::from_rgb(66, 52, 58));
            painter.text(
                clr_rect.center(),
                Align2::CENTER_CENTER,
                "Clear",
                FontId::proportional((9.5 * z).max(7.5)),
                Color32::WHITE,
            );
            if interactive && ui.allocate_rect(clr_rect, Sense::click()).clicked() {
                lines.clear();
            }
        }

        NodeKind::ControlForgeTag {
            host,
            tag,
            enabled,
            online,
            last_value,
            last_error,
            ..
        } => {
            let inner = body_rect.shrink2(EguiVec2::new(6.0 * z, 4.0 * z));
            if interactive {
                let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(inner));
                cui.vertical(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(host)
                            .hint_text("127.0.0.1:8080")
                            .desired_width(inner.width() - 4.0)
                            .font(FontId::monospace((10.0 * z).max(8.0))),
                    );
                    ui.add_space(2.0);
                    ui.add(
                        egui::TextEdit::singleline(tag)
                            .hint_text("Main.TagName")
                            .desired_width(inner.width() - 4.0)
                            .font(FontId::monospace((10.0 * z).max(8.0))),
                    );
                    ui.add_space(3.0);
                    ui.horizontal(|ui| {
                        let btn = egui::Button::new(
                            egui::RichText::new(if *enabled { "POLLING" } else { "CONNECT" })
                                .color(Color32::WHITE)
                                .size((9.5 * z).max(7.5)),
                        )
                        .fill(if *online {
                            Color32::from_rgb(42, 154, 84)
                        } else if *enabled {
                            Color32::from_rgb(176, 126, 38)
                        } else {
                            Color32::from_rgb(56, 66, 80)
                        });
                        if ui.add(btn).clicked() {
                            *enabled = !*enabled;
                        }
                        let val_txt = if *online {
                            last_value.as_str()
                        } else if let Some(err) = last_error {
                            err.as_str()
                        } else {
                            "offline"
                        };
                        ui.colored_label(
                            if *online {
                                Color32::from_rgb(92, 232, 142)
                            } else {
                                Color32::from_rgb(164, 174, 188)
                            },
                            val_txt,
                        );
                    });
                });
            } else {
                painter.text(
                    inner.center(),
                    Align2::CENTER_CENTER,
                    format!("{}\n{}", tag, if *online { last_value.as_str() } else { "offline" }),
                    FontId::monospace(10.0 * z),
                    Color32::WHITE,
                );
            }
        }

        // ── Sequencer (64-Step / 4-Bar), Arpeggiator, Synth FX, DSP Code, Wireless Presets ──
        NodeKind::StepSequencer {
            bpm,
            playing,
            step_count,
            steps_active,
            steps_note,
            view_page,
            current_step,
            ..
        } => {
            let max_s = ff_engine::graph::MAX_SEQ_STEPS;
            if steps_active.len() < max_s {
                steps_active.resize(max_s, false);
            }
            if steps_note.len() < max_s {
                steps_note.resize(max_s, 48);
            }
            let total_len = (*step_count).clamp(16, max_s);
            let num_pages = (total_len + 15) / 16;
            // view_page: 0 = ALL bars stacked simultaneously, 1..=num_pages = zoomed single bar
            if *view_page > num_pages {
                *view_page = 0;
            }
            let playing_page = (*current_step / 16).min(num_pages - 1);

            let top_h = 22.0 * z;
            let bar = Rect::from_min_max(
                body_rect.min + EguiVec2::new(6.0 * z, 4.0 * z),
                Pos2::new(body_rect.right() - 6.0 * z, body_rect.top() + top_h),
            );
            let play_btn = Rect::from_min_size(bar.min, EguiVec2::new(44.0 * z, bar.height()));
            painter.rect_filled(
                play_btn,
                3.0,
                if *playing {
                    Color32::from_rgb(42, 168, 86)
                } else {
                    Color32::from_rgb(56, 66, 80)
                },
            );
            painter.text(
                play_btn.center(),
                Align2::CENTER_CENTER,
                if *playing { "STOP" } else { "PLAY" },
                FontId::monospace((8.8 * z).max(7.0)),
                Color32::WHITE,
            );
            if interactive && ui.allocate_rect(play_btn, Sense::click()).clicked() {
                *playing = !*playing;
            }

            let bpm_dn = Rect::from_min_size(
                Pos2::new(play_btn.right() + 4.0 * z, bar.top()),
                EguiVec2::new(15.0 * z, bar.height()),
            );
            let bpm_up = Rect::from_min_size(
                Pos2::new(bpm_dn.right() + 38.0 * z, bar.top()),
                EguiVec2::new(15.0 * z, bar.height()),
            );
            painter.rect_filled(bpm_dn, 3.0, Color32::from_rgb(46, 54, 68));
            painter.text(bpm_dn.center(), Align2::CENTER_CENTER, "-", FontId::monospace(9.0 * z), Color32::WHITE);
            painter.text(
                Pos2::new(bpm_dn.right() + 19.0 * z, bar.center().y),
                Align2::CENTER_CENTER,
                format!("{:.0}", *bpm),
                FontId::monospace((8.8 * z).max(7.0)),
                Color32::from_rgb(220, 232, 246),
            );
            painter.rect_filled(bpm_up, 3.0, Color32::from_rgb(46, 54, 68));
            painter.text(bpm_up.center(), Align2::CENTER_CENTER, "+", FontId::monospace(9.0 * z), Color32::WHITE);
            if interactive {
                if ui.allocate_rect(bpm_dn, Sense::click()).clicked() {
                    *bpm = (*bpm - 4.0).clamp(40.0, 240.0);
                }
                if ui.allocate_rect(bpm_up, Sense::click()).clicked() {
                    *bpm = (*bpm + 4.0).clamp(40.0, 240.0);
                }
            }

            // Length cycle button (16 / 32 / 64 steps)
            let len_btn = Rect::from_min_size(
                Pos2::new(bpm_up.right() + 4.0 * z, bar.top()),
                EguiVec2::new(32.0 * z, bar.height()),
            );
            painter.rect_filled(len_btn, 3.0, Color32::from_rgb(44, 64, 88));
            painter.text(
                len_btn.center(),
                Align2::CENTER_CENTER,
                format!("{}st", total_len),
                FontId::monospace((8.2 * z).max(6.8)),
                Color32::from_rgb(164, 218, 255),
            );
            if interactive && ui.allocate_rect(len_btn, Sense::click()).clicked() {
                *step_count = match total_len {
                    16 => 32,
                    32 => 64,
                    _ => 16,
                };
                *view_page = 0;
            }

            // View tabs: ALL (all 64 steps visible at once!) + B1..B4 (single-bar zoom)
            let mut cursor_x = len_btn.right() + 4.0 * z;
            let all_tab = Rect::from_min_size(
                Pos2::new(cursor_x, bar.top()),
                EguiVec2::new(26.0 * z, bar.height()),
            );
            painter.rect_filled(
                all_tab,
                3.0,
                if *view_page == 0 {
                    Color32::from_rgb(48, 126, 214)
                } else {
                    Color32::from_rgb(36, 44, 56)
                },
            );
            painter.text(all_tab.center(), Align2::CENTER_CENTER, "All", FontId::monospace((8.2 * z).max(6.8)), Color32::WHITE);
            if interactive && ui.allocate_rect(all_tab, Sense::click()).clicked() {
                *view_page = 0;
            }
            cursor_x = all_tab.right() + 3.0 * z;

            for pg in 0..num_pages {
                let tab = Rect::from_min_size(
                    Pos2::new(cursor_x, bar.top()),
                    EguiVec2::new(22.0 * z, bar.height()),
                );
                let is_sel = *view_page == pg + 1;
                let is_play_bar = *playing && playing_page == pg;
                let fill = if is_sel {
                    Color32::from_rgb(48, 126, 214)
                } else if is_play_bar {
                    Color32::from_rgb(38, 134, 78)
                } else {
                    Color32::from_rgb(36, 44, 56)
                };
                painter.rect_filled(tab, 3.0, fill);
                if is_play_bar {
                    painter.rect_stroke(tab, 3.0, Stroke::new(1.5, Color32::from_rgb(96, 244, 146)), StrokeKind::Inside);
                }
                painter.text(
                    tab.center(),
                    Align2::CENTER_CENTER,
                    format!("B{}", pg + 1),
                    FontId::monospace((8.2 * z).max(6.8)),
                    Color32::WHITE,
                );
                if interactive && ui.allocate_rect(tab, Sense::click()).clicked() {
                    *view_page = pg + 1;
                }
                cursor_x = tab.right() + 2.5 * z;
            }

            // Quick right-side pattern buttons: Sav, Ld, Rnd, Clr
            let clr_btn = Rect::from_min_size(
                Pos2::new(bar.right() - 24.0 * z, bar.top()),
                EguiVec2::new(24.0 * z, bar.height()),
            );
            let rnd_btn = Rect::from_min_size(
                Pos2::new(clr_btn.left() - 27.0 * z, bar.top()),
                EguiVec2::new(25.0 * z, bar.height()),
            );
            let ld_btn = Rect::from_min_size(
                Pos2::new(rnd_btn.left() - 24.0 * z, bar.top()),
                EguiVec2::new(22.0 * z, bar.height()),
            );
            let sav_btn = Rect::from_min_size(
                Pos2::new(ld_btn.left() - 27.0 * z, bar.top()),
                EguiVec2::new(25.0 * z, bar.height()),
            );
            painter.rect_filled(sav_btn, 3.0, Color32::from_rgb(38, 92, 128));
            painter.text(sav_btn.center(), Align2::CENTER_CENTER, "Sav", FontId::monospace((7.8 * z).max(6.5)), Color32::WHITE);
            painter.rect_filled(ld_btn, 3.0, Color32::from_rgb(44, 78, 98));
            painter.text(ld_btn.center(), Align2::CENTER_CENTER, "Ld", FontId::monospace((7.8 * z).max(6.5)), Color32::WHITE);
            painter.rect_filled(rnd_btn, 3.0, Color32::from_rgb(76, 54, 118));
            painter.text(rnd_btn.center(), Align2::CENTER_CENTER, "Rnd", FontId::monospace((7.8 * z).max(6.5)), Color32::WHITE);
            painter.rect_filled(clr_btn, 3.0, Color32::from_rgb(74, 44, 48));
            painter.text(clr_btn.center(), Align2::CENTER_CENTER, "Clr", FontId::monospace((7.8 * z).max(6.5)), Color32::WHITE);
            if interactive {
                if ui.allocate_rect(sav_btn, Sense::click()).clicked() {
                    preset_action = Some(PresetAction::SaveSeq(node.id));
                }
                if ui.allocate_rect(ld_btn, Sense::click()).clicked() {
                    preset_action = Some(PresetAction::LoadSeq(node.id));
                }
                if ui.allocate_rect(rnd_btn, Sense::click()).clicked() {
                    let mut seed = (ui.input(|i| i.time) * 1_000_000.0) as u64 ^ node.id.wrapping_mul(2654435761);
                    let scale: [u8; 8] = [0, 2, 3, 5, 7, 8, 10, 12];
                    let shifts: [i8; 4] = [0, 0, -4, -2];
                    for bar_i in 0..4 {
                        for k in 0..16 {
                            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                            let idx = bar_i * 16 + k;
                            let prob = if k % 4 == 0 { 85 } else { 52 };
                            let on = ((seed >> 33) % 100) < prob;
                            steps_active[idx] = on;
                            let deg = scale[((seed >> 16) as usize) % scale.len()];
                            let oct = if ((seed >> 24) % 5) == 0 { 12 } else { 0 };
                            steps_note[idx] = (48i16 + deg as i16 + oct + shifts[bar_i] as i16).clamp(36, 72) as u8;
                        }
                    }
                }
                if ui.allocate_rect(clr_btn, Sense::click()).clicked() {
                    if *view_page == 0 {
                        for s in 0..total_len {
                            steps_active[s] = false;
                        }
                    } else {
                        let base = (*view_page - 1) * 16;
                        for s in 0..16 {
                            steps_active[base + s] = false;
                        }
                    }
                }
            }

            let grid = Rect::from_min_max(
                Pos2::new(body_rect.left() + 6.0 * z, bar.bottom() + 4.0 * z),
                body_rect.max - EguiVec2::new(6.0 * z, 4.0 * z),
            );

            if *view_page == 0 && num_pages > 1 {
                // ── ALL-STEPS MULTI-BAR GRID (all 32 or all 64 steps visible & editable simultaneously!) ──
                let label_w = 24.0 * z;
                let row_gap = 3.0 * z;
                let row_h = ((grid.height() - row_gap * (num_pages - 1) as f32) / num_pages as f32).max(16.0);
                let steps_left = grid.left() + label_w;
                let col_w = (grid.right() - steps_left) / 16.0;

                for pg in 0..num_pages {
                    let y0 = grid.top() + pg as f32 * (row_h + row_gap);
                    let y1 = y0 + row_h;
                    let lbl_rect = Rect::from_min_max(Pos2::new(grid.left(), y0), Pos2::new(steps_left - 2.0 * z, y1));
                    let is_play_row = *playing && playing_page == pg;
                    painter.rect_filled(
                        lbl_rect,
                        2.0,
                        if is_play_row {
                            Color32::from_rgb(36, 124, 72)
                        } else {
                            Color32::from_rgb(26, 34, 46)
                        },
                    );
                    painter.text(
                        lbl_rect.center(),
                        Align2::CENTER_CENTER,
                        format!("B{}", pg + 1),
                        FontId::monospace((8.0 * z).max(6.5)),
                        Color32::from_rgb(186, 214, 240),
                    );
                    if interactive && ui.allocate_rect(lbl_rect, Sense::click()).clicked() {
                        *view_page = pg + 1;
                    }

                    let page_base = pg * 16;
                    for col in 0..16 {
                        let s = page_base + col;
                        let x0 = steps_left + col as f32 * col_w + 1.0;
                        let x1 = steps_left + (col + 1) as f32 * col_w - 1.0;
                        let cell = Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1));
                        let is_cur = *playing && *current_step == s;
                        let active = steps_active[s];

                        // Cell background (beats 1/5/9/13 slightly lighter)
                        painter.rect_filled(
                            cell,
                            2.0,
                            if is_cur && active {
                                Color32::from_rgb(66, 224, 122)
                            } else if is_cur {
                                Color32::from_rgb(76, 90, 110)
                            } else if col % 4 == 0 {
                                Color32::from_rgb(28, 36, 48)
                            } else {
                                Color32::from_rgb(20, 26, 36)
                            },
                        );

                        // Pitch-height bar fill inside each active cell (drag vertically to change note!)
                        if active {
                            let norm = ((steps_note[s] as f32 - 36.0) / 36.0).clamp(0.12, 1.0);
                            let fill_h = norm * (cell.height() - 2.0);
                            let fill_r = Rect::from_min_max(
                                Pos2::new(cell.left() + 1.0, cell.bottom() - 1.0 - fill_h),
                                Pos2::new(cell.right() - 1.0, cell.bottom() - 1.0),
                            );
                            painter.rect_filled(
                                fill_r,
                                1.5,
                                if is_cur {
                                    Color32::from_rgb(246, 210, 74)
                                } else {
                                    Color32::from_rgb(48, 148, 212)
                                },
                            );
                        }

                        painter.text(
                            cell.center(),
                            Align2::CENTER_CENTER,
                            if active {
                                midi_note_name(steps_note[s])
                            } else {
                                format!("{}", s + 1)
                            },
                            FontId::monospace((7.0 * z).max(5.8)),
                            if active {
                                Color32::WHITE
                            } else {
                                Color32::from_rgb(94, 108, 128)
                            },
                        );

                        if interactive {
                            let resp = ui.allocate_rect(cell, Sense::click_and_drag());
                            if resp.clicked() {
                                steps_active[s] = !steps_active[s];
                            } else if resp.dragged() {
                                let dy = -resp.drag_delta().y;
                                if dy.abs() > 0.25 {
                                    let delta = (dy * 0.22).round() as i32;
                                    if delta != 0 {
                                        steps_note[s] = (steps_note[s] as i32 + delta).clamp(36, 72) as u8;
                                        steps_active[s] = true;
                                    }
                                }
                            }
                        }
                    }
                }
            } else {
                // ── SINGLE-BAR ZOOM VIEW (16 tall pitch sliders + gate pads for Bar B1/B2/B3/B4) ──
                let page_idx = if *view_page == 0 { 0 } else { *view_page - 1 };
                let page_base = page_idx * 16;
                let col_w = grid.width() / 16.0;
                let pad_h = 18.0 * z;
                let pitch_h = (grid.height() - pad_h - 4.0 * z).max(16.0);

                for col in 0..16 {
                    let s = page_base + col;
                    let x0 = grid.left() + col as f32 * col_w + 1.5;
                    let x1 = grid.left() + (col + 1) as f32 * col_w - 1.5;
                    let pitch_rect = Rect::from_min_max(
                        Pos2::new(x0, grid.top()),
                        Pos2::new(x1, grid.top() + pitch_h),
                    );
                    let pad_rect = Rect::from_min_max(
                        Pos2::new(x0, grid.bottom() - pad_h),
                        Pos2::new(x1, grid.bottom()),
                    );
                    let is_cur = *playing && *current_step == s;
                    let active = steps_active[s];

                    painter.rect_filled(
                        pitch_rect,
                        2.0,
                        if col % 4 == 0 {
                            Color32::from_rgb(24, 32, 44)
                        } else {
                            Color32::from_rgb(18, 24, 34)
                        },
                    );
                    let norm = ((steps_note[s] as f32 - 36.0) / 36.0).clamp(0.05, 1.0);
                    let bar_h = norm * pitch_rect.height();
                    let filled = Rect::from_min_max(
                        Pos2::new(pitch_rect.left() + 1.0, pitch_rect.bottom() - bar_h),
                        Pos2::new(pitch_rect.right() - 1.0, pitch_rect.bottom()),
                    );
                    let bar_col = if !active {
                        Color32::from_rgb(48, 56, 68)
                    } else if is_cur {
                        Color32::from_rgb(246, 206, 68)
                    } else {
                        Color32::from_rgb(56, 178, 240)
                    };
                    painter.rect_filled(filled, 2.0, bar_col);
                    painter.text(
                        Pos2::new(pitch_rect.center().x, pitch_rect.top() + 7.0 * z),
                        Align2::CENTER_CENTER,
                        format!("{}", s + 1),
                        FontId::monospace((6.8 * z).max(5.5)),
                        Color32::from_rgb(138, 156, 178),
                    );

                    painter.rect_filled(
                        pad_rect,
                        2.0,
                        if is_cur && active {
                            Color32::from_rgb(76, 238, 132)
                        } else if active {
                            Color32::from_rgb(218, 72, 76)
                        } else if is_cur {
                            Color32::from_rgb(82, 94, 112)
                        } else {
                            Color32::from_rgb(36, 44, 56)
                        },
                    );
                    painter.text(
                        pad_rect.center(),
                        Align2::CENTER_CENTER,
                        midi_note_name(steps_note[s]),
                        FontId::monospace((7.2 * z).max(6.0)),
                        Color32::WHITE,
                    );

                    if interactive {
                        let p_resp = ui.allocate_rect(pitch_rect, Sense::click_and_drag());
                        if p_resp.dragged() || p_resp.clicked() {
                            if let Some(pos) = p_resp.interact_pointer_pos() {
                                let t = (1.0 - (pos.y - pitch_rect.top()) / pitch_rect.height()).clamp(0.0, 1.0);
                                steps_note[s] = (36.0 + t * 36.0).round() as u8;
                                steps_active[s] = true;
                            }
                        }
                        if ui.allocate_rect(pad_rect, Sense::click()).clicked() {
                            steps_active[s] = !steps_active[s];
                        }
                    }
                }
            }
        }

        NodeKind::MidiArp {
            mode,
            bpm,
            rate_div,
            enabled,
            ..
        } => {
            let row1 = Rect::from_min_max(
                body_rect.min + EguiVec2::new(6.0 * z, 5.0 * z),
                Pos2::new(body_rect.right() - 6.0 * z, body_rect.top() + 25.0 * z),
            );
            let bw = row1.width() / ArpMode::ALL.len() as f32;
            for (i, &am) in ArpMode::ALL.iter().enumerate() {
                let r = Rect::from_min_max(
                    Pos2::new(row1.left() + i as f32 * bw + 1.0, row1.top()),
                    Pos2::new(row1.left() + (i + 1) as f32 * bw - 1.0, row1.bottom()),
                );
                painter.rect_filled(
                    r,
                    3.0,
                    if *mode == am {
                        Color32::from_rgb(206, 68, 72)
                    } else {
                        Color32::from_rgb(42, 50, 62)
                    },
                );
                painter.text(r.center(), Align2::CENTER_CENTER, am.label(), FontId::monospace((8.5 * z).max(7.0)), Color32::WHITE);
                if interactive && ui.allocate_rect(r, Sense::click()).clicked() {
                    *mode = am;
                }
            }
            let row2 = Rect::from_min_max(
                Pos2::new(body_rect.left() + 6.0 * z, row1.bottom() + 6.0 * z),
                body_rect.max - EguiVec2::new(6.0 * z, 6.0 * z),
            );
            let on_r = Rect::from_min_size(row2.min, EguiVec2::new(44.0 * z, row2.height()));
            painter.rect_filled(
                on_r,
                3.0,
                if *enabled { Color32::from_rgb(42, 156, 86) } else { Color32::from_rgb(60, 68, 80) },
            );
            painter.text(on_r.center(), Align2::CENTER_CENTER, if *enabled { "ON" } else { "BYP" }, FontId::monospace(9.5 * z), Color32::WHITE);
            if interactive && ui.allocate_rect(on_r, Sense::click()).clicked() {
                *enabled = !*enabled;
            }
            let div_r = Rect::from_min_size(Pos2::new(on_r.right() + 6.0 * z, row2.top()), EguiVec2::new(42.0 * z, row2.height()));
            let div_lbl = match *rate_div {
                2 => "1/8",
                8 => "1/32",
                _ => "1/16",
            };
            painter.rect_filled(div_r, 3.0, Color32::from_rgb(46, 56, 70));
            painter.text(div_r.center(), Align2::CENTER_CENTER, div_lbl, FontId::monospace(9.5 * z), Color32::WHITE);
            if interactive && ui.allocate_rect(div_r, Sense::click()).clicked() {
                *rate_div = match *rate_div {
                    2 => 4,
                    4 => 8,
                    _ => 2,
                };
            }
            painter.text(
                Pos2::new(row2.right(), row2.center().y),
                Align2::RIGHT_CENTER,
                format!("{:.0} BPM", *bpm),
                FontId::monospace(9.5 * z),
                Color32::from_rgb(198, 212, 230),
            );
        }

        NodeKind::AudioDrive { mode, drive, mix } => {
            let row = Rect::from_min_max(
                body_rect.min + EguiVec2::new(6.0 * z, 6.0 * z),
                Pos2::new(body_rect.right() - 6.0 * z, body_rect.top() + 26.0 * z),
            );
            let bw = row.width() / DriveMode::ALL.len() as f32;
            for (i, &dm) in DriveMode::ALL.iter().enumerate() {
                let r = Rect::from_min_max(
                    Pos2::new(row.left() + i as f32 * bw + 1.0, row.top()),
                    Pos2::new(row.left() + (i + 1) as f32 * bw - 1.0, row.bottom()),
                );
                painter.rect_filled(
                    r,
                    3.0,
                    if *mode == dm {
                        Color32::from_rgb(218, 122, 46)
                    } else {
                        Color32::from_rgb(40, 48, 60)
                    },
                );
                painter.text(r.center(), Align2::CENTER_CENTER, dm.label(), FontId::monospace((8.5 * z).max(7.0)), Color32::WHITE);
                if interactive && ui.allocate_rect(r, Sense::click()).clicked() {
                    *mode = dm;
                }
            }
            painter.text(
                Pos2::new(body_rect.center().x, body_rect.bottom() - 12.0 * z),
                Align2::CENTER_CENTER,
                format!("{:.1}x · mix {:.0}%", *drive, *mix * 100.0),
                FontId::monospace(9.5 * z),
                Color32::from_rgb(242, 188, 118),
            );
        }

        NodeKind::AudioChorus {
            rate_hz,
            depth_ms,
            mix,
        } => {
            painter.text(
                Pos2::new(body_rect.center().x, body_rect.center().y - 9.0 * z),
                Align2::CENTER_CENTER,
                format!("{:.2}Hz · {:.1}ms", *rate_hz, *depth_ms),
                FontId::monospace(10.0 * z),
                Color32::from_rgb(138, 198, 255),
            );
            painter.text(
                Pos2::new(body_rect.center().x, body_rect.center().y + 10.0 * z),
                Align2::CENTER_CENTER,
                format!("mix {:.0}%", *mix * 100.0),
                FontId::monospace(9.5 * z),
                Color32::from_rgb(186, 208, 232),
            );
        }

        NodeKind::AudioReverb {
            room_size,
            damping,
            mix,
        } => {
            painter.text(
                Pos2::new(body_rect.center().x, body_rect.center().y - 9.0 * z),
                Align2::CENTER_CENTER,
                format!("room {:.0}% · damp {:.0}%", *room_size * 100.0, *damping * 100.0),
                FontId::monospace(9.5 * z),
                Color32::from_rgb(138, 198, 255),
            );
            painter.text(
                Pos2::new(body_rect.center().x, body_rect.center().y + 10.0 * z),
                Align2::CENTER_CENTER,
                format!("mix {:.0}%", *mix * 100.0),
                FontId::monospace(9.5 * z),
                Color32::from_rgb(186, 208, 232),
            );
        }

        NodeKind::DspCodeCard {
            code,
            enabled,
            last_error,
        } => {
            let footer_h = 28.0 * z;
            let code_rect = Rect::from_min_max(
                body_rect.min + EguiVec2::new(4.0 * z, 4.0 * z),
                Pos2::new(body_rect.right() - 4.0 * z, body_rect.bottom() - footer_h),
            );
            let footer_rect = Rect::from_min_max(
                Pos2::new(body_rect.left() + 4.0 * z, body_rect.bottom() - footer_h + 2.0 * z),
                body_rect.max - EguiVec2::new(4.0 * z, 4.0 * z),
            );
            if interactive {
                let mut child_ui = ui.new_child(egui::UiBuilder::new().max_rect(code_rect));
                egui::ScrollArea::vertical()
                    .id_salt(("dsp_code_scroll", node.id))
                    .show(&mut child_ui, |ui| {
                        ui.add_sized(
                            code_rect.size(),
                            egui::TextEdit::multiline(code)
                                .code_editor()
                                .font(FontId::monospace((10.5 * z).max(8.5))),
                        );
                    });
            }
            let has_err = last_error.is_some();
            painter.rect_filled(
                footer_rect,
                3.0,
                if has_err {
                    Color32::from_rgb(66, 22, 24)
                } else {
                    Color32::from_rgb(18, 30, 46)
                },
            );
            let on_btn = Rect::from_min_max(
                Pos2::new(footer_rect.right() - 34.0 * z, footer_rect.top() + 2.0 * z),
                Pos2::new(footer_rect.right() - 2.0 * z, footer_rect.bottom() - 2.0 * z),
            );
            painter.text(
                Pos2::new(footer_rect.left() + 6.0 * z, footer_rect.center().y),
                Align2::LEFT_CENTER,
                last_error
                    .as_deref()
                    .unwrap_or("48 kHz Bytecode VM — OK"),
                FontId::monospace((9.0 * z).max(7.5)),
                if has_err {
                    Color32::from_rgb(255, 138, 132)
                } else {
                    Color32::from_rgb(112, 198, 255)
                },
            );
            painter.rect_filled(
                on_btn,
                3.0,
                if *enabled { Color32::from_rgb(46, 136, 224) } else { Color32::from_rgb(76, 46, 48) },
            );
            painter.text(on_btn.center(), Align2::CENTER_CENTER, if *enabled { "ON" } else { "OFF" }, FontId::monospace((8.5 * z).max(7.0)), Color32::WHITE);
            if interactive && ui.allocate_rect(on_btn, Sense::click()).clicked() {
                *enabled = !*enabled;
            }
        }

        NodeKind::PresetManager { presets, current } => {
            let name = presets
                .get(*current)
                .map(|p| p.name.as_str())
                .unwrap_or("(No Presets)");
            let top = Rect::from_min_max(
                body_rect.min + EguiVec2::new(6.0 * z, 4.0 * z),
                Pos2::new(body_rect.right() - 6.0 * z, body_rect.top() + 27.0 * z),
            );
            let label_txt = format!(
                "{}/{}  {}",
                if presets.is_empty() { 0 } else { *current + 1 },
                presets.len(),
                name
            );
            if interactive && !presets.is_empty() {
                let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(top));
                let mut picked = *current;
                egui::ComboBox::from_id_salt(("preset_dd", node.id))
                    .selected_text(&label_txt)
                    .width(top.width())
                    .show_ui(&mut cui, |ui| {
                        for (i, p) in presets.iter().enumerate() {
                            if ui
                                .selectable_value(&mut picked, i, format!("{:2}. {}", i + 1, p.name))
                                .clicked()
                            {
                                preset_action = Some(PresetAction::Select(node.id, i));
                            }
                        }
                    });
            } else {
                painter.rect_filled(top, 3.0, Color32::from_rgb(16, 24, 34));
                painter.rect_stroke(top, 3.0, Stroke::new(1.0, Color32::from_rgb(66, 94, 126)), StrokeKind::Outside);
                painter.text(
                    Pos2::new(top.left() + 6.0 * z, top.center().y),
                    Align2::LEFT_CENTER,
                    &label_txt,
                    FontId::monospace((10.0 * z).max(8.0)),
                    Color32::from_rgb(138, 232, 174),
                );
            }

            let row = Rect::from_min_max(
                Pos2::new(body_rect.left() + 6.0 * z, top.bottom() + 6.0 * z),
                body_rect.max - EguiVec2::new(6.0 * z, 5.0 * z),
            );
            let bw = row.width() / 4.0;
            let btns = [
                ("<", PresetAction::Prev(node.id)),
                (">", PresetAction::Next(node.id)),
                ("Save", PresetAction::SaveCurrent(node.id)),
                ("+New", PresetAction::AddNew(node.id)),
            ];
            for (i, (lbl, act)) in btns.into_iter().enumerate() {
                let r = Rect::from_min_max(
                    Pos2::new(row.left() + i as f32 * bw + 1.5, row.top()),
                    Pos2::new(row.left() + (i + 1) as f32 * bw - 1.5, row.bottom()),
                );
                painter.rect_filled(r, 3.0, Color32::from_rgb(48, 60, 76));
                painter.text(r.center(), Align2::CENTER_CENTER, lbl, FontId::monospace((9.5 * z).max(7.5)), Color32::WHITE);
                if interactive && ui.allocate_rect(r, Sense::click()).clicked() {
                    preset_action = Some(act);
                }
            }
        }
    }

    preset_action
}

fn midi_note_name(note: u8) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    let oct = (note as i32 / 12) - 1;
    format!("{}{}", NAMES[(note % 12) as usize], oct)
}

fn draw_wave_picker(
    ui: &mut Ui,
    painter: &egui::Painter,
    body_rect: Rect,
    waveform: &mut OscWave,
    interactive: bool,
    z: f32,
) {
    let btn_row = Rect::from_min_max(
        Pos2::new(body_rect.left() + 6.0 * z, body_rect.top() + 6.0 * z),
        Pos2::new(body_rect.right() - 6.0 * z, body_rect.top() + 26.0 * z),
    );
    let w = btn_row.width() / OscWave::ALL.len() as f32;
    for (i, &wf) in OscWave::ALL.iter().enumerate() {
        let r = Rect::from_min_max(
            Pos2::new(btn_row.left() + i as f32 * w + 1.0, btn_row.top()),
            Pos2::new(btn_row.left() + (i + 1) as f32 * w - 1.0, btn_row.bottom()),
        );
        let active = *waveform == wf;
        painter.rect_filled(
            r,
            3.0,
            if active {
                Color32::from_rgb(52, 138, 226)
            } else {
                Color32::from_rgb(38, 46, 58)
            },
        );
        painter.text(
            r.center(),
            Align2::CENTER_CENTER,
            wf.label(),
            FontId::monospace((8.5 * z).max(7.0)),
            Color32::WHITE,
        );
        if interactive && ui.allocate_rect(r, Sense::click()).clicked() {
            *waveform = wf;
        }
    }
}

fn draw_op_symbol(painter: &egui::Painter, rect: Rect, sym: &str, z: f32) {
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        sym,
        FontId::monospace(16.0 * z),
        Color32::from_rgb(220, 232, 244),
    );
}

fn draw_probe_pill(painter: &egui::Painter, rect: Rect, text: &str, color: Color32, z: f32) {
    let inner = rect.shrink2(EguiVec2::new(6.0 * z, 4.0 * z));
    painter.rect_filled(inner, 3.0, Color32::from_rgb(16, 22, 30));
    painter.rect_stroke(inner, 3.0, Stroke::new(1.0, Color32::from_rgb(56, 74, 92)), StrokeKind::Outside);
    painter.text(
        inner.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::monospace(11.5 * z),
        color,
    );
}

fn draw_arc(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    start_rad: f32,
    end_rad: f32,
    width: f32,
    color: Color32,
) {
    let steps = 28usize;
    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let a = start_rad + (end_rad - start_rad) * t;
        pts.push(Pos2::new(center.x + a.cos() * radius, center.y + a.sin() * radius));
    }
    painter.add(Shape::line(pts, Stroke::new(width, color)));
}

/// Render Lua-emitted vector `DrawCmd`s mapped cleanly onto `rect`.
pub fn render_draw_cmds(painter: &egui::Painter, rect: Rect, cmds: &[DrawCmd]) {
    let sx = rect.width() / 240.0;
    let sy = rect.height() / 200.0;
    let s = sx.min(sy);
    let p = |x: f32, y: f32| Pos2::new(rect.left() + x * sx, rect.top() + y * sy);

    for cmd in cmds {
        match cmd {
            DrawCmd::Clear { color } => {
                painter.rect_filled(rect, 3.0, parse_hex_color(color, Color32::from_rgb(14, 22, 32)));
            }
            DrawCmd::Rect {
                x,
                y,
                w,
                h,
                color,
                fill,
                stroke,
            } => {
                let r = Rect::from_min_max(p(*x, *y), p(*x + *w, *y + *h));
                let col = parse_hex_color(color, Color32::WHITE);
                if *fill {
                    painter.rect_filled(r, 0.0, col);
                } else {
                    painter.rect_stroke(r, 0.0, Stroke::new(*stroke * s, col), StrokeKind::Middle);
                }
            }
            DrawCmd::RoundRect {
                x,
                y,
                w,
                h,
                radius,
                color,
                fill,
                stroke,
            } => {
                let r = Rect::from_min_max(p(*x, *y), p(*x + *w, *y + *h));
                let col = parse_hex_color(color, Color32::WHITE);
                if *fill {
                    painter.rect_filled(r, *radius * s, col);
                } else {
                    painter.rect_stroke(r, *radius * s, Stroke::new(*stroke * s, col), StrokeKind::Middle);
                }
            }
            DrawCmd::Circle {
                cx,
                cy,
                r,
                color,
                fill,
                stroke,
            } => {
                let col = parse_hex_color(color, Color32::WHITE);
                if *fill {
                    painter.circle_filled(p(*cx, *cy), *r * s, col);
                } else {
                    painter.circle_stroke(p(*cx, *cy), *r * s, Stroke::new(*stroke * s, col));
                }
            }
            DrawCmd::Line {
                x1,
                y1,
                x2,
                y2,
                width,
                color,
            } => {
                let col = parse_hex_color(color, Color32::WHITE);
                painter.line_segment([p(*x1, *y1), p(*x2, *y2)], Stroke::new(*width * s, col));
            }
            DrawCmd::Arc {
                cx,
                cy,
                r,
                start_deg,
                end_deg,
                width,
                color,
            } => {
                let col = parse_hex_color(color, Color32::WHITE);
                draw_arc(
                    painter,
                    p(*cx, *cy),
                    *r * s,
                    start_deg.to_radians(),
                    end_deg.to_radians(),
                    *width * s,
                    col,
                );
            }
            DrawCmd::Text {
                x,
                y,
                text,
                size,
                color,
                center,
            } => {
                let col = parse_hex_color(color, Color32::WHITE);
                let align = if *center {
                    Align2::CENTER_CENTER
                } else {
                    Align2::LEFT_TOP
                };
                painter.text(
                    p(*x, *y),
                    align,
                    text,
                    FontId::proportional((*size * s).max(8.0)),
                    col,
                );
            }
        }
    }
}
