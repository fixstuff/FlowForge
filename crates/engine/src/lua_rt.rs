use std::cell::RefCell;
use std::rc::Rc;

use mlua::{HookTriggers, Lua, StdLib, UserData, UserDataMethods, Value as LuaValue};

use crate::types::{DrawCmd, Value};

#[derive(Default)]
struct CanvasSink {
    cmds: Vec<DrawCmd>,
}

struct LuaCanvas(Rc<RefCell<CanvasSink>>);

impl UserData for LuaCanvas {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("clear", |_, this, color: String| {
            this.0.borrow_mut().cmds.push(DrawCmd::Clear { color });
            Ok(())
        });
        methods.add_method(
            "rect",
            |_, this, (x, y, w, h, color, fill, stroke): (f32, f32, f32, f32, String, Option<bool>, Option<f32>)| {
                this.0.borrow_mut().cmds.push(DrawCmd::Rect {
                    x,
                    y,
                    w,
                    h,
                    color,
                    fill: fill.unwrap_or(true),
                    stroke: stroke.unwrap_or(1.5),
                });
                Ok(())
            },
        );
        methods.add_method(
            "round_rect",
            |_, this, (x, y, w, h, radius, color, fill, stroke): (f32, f32, f32, f32, f32, String, Option<bool>, Option<f32>)| {
                this.0.borrow_mut().cmds.push(DrawCmd::RoundRect {
                    x,
                    y,
                    w,
                    h,
                    radius,
                    color,
                    fill: fill.unwrap_or(true),
                    stroke: stroke.unwrap_or(1.5),
                });
                Ok(())
            },
        );
        methods.add_method(
            "circle",
            |_, this, (cx, cy, r, color, fill, stroke): (f32, f32, f32, String, Option<bool>, Option<f32>)| {
                this.0.borrow_mut().cmds.push(DrawCmd::Circle {
                    cx,
                    cy,
                    r,
                    color,
                    fill: fill.unwrap_or(true),
                    stroke: stroke.unwrap_or(1.5),
                });
                Ok(())
            },
        );
        methods.add_method(
            "line",
            |_, this, (x1, y1, x2, y2, width, color): (f32, f32, f32, f32, f32, String)| {
                this.0.borrow_mut().cmds.push(DrawCmd::Line {
                    x1,
                    y1,
                    x2,
                    y2,
                    width,
                    color,
                });
                Ok(())
            },
        );
        methods.add_method(
            "arc",
            |_, this, (cx, cy, r, start_deg, end_deg, width, color): (f32, f32, f32, f32, f32, f32, String)| {
                this.0.borrow_mut().cmds.push(DrawCmd::Arc {
                    cx,
                    cy,
                    r,
                    start_deg,
                    end_deg,
                    width,
                    color,
                });
                Ok(())
            },
        );
        methods.add_method(
            "text",
            |_, this, (x, y, text, size, color, center): (f32, f32, String, Option<f32>, Option<String>, Option<bool>)| {
                this.0.borrow_mut().cmds.push(DrawCmd::Text {
                    x,
                    y,
                    text,
                    size: size.unwrap_or(14.0),
                    color: color.unwrap_or_else(|| "#e8eef5".into()),
                    center: center.unwrap_or(false),
                });
                Ok(())
            },
        );
    }
}

pub struct LuaEvalResult {
    pub outputs: Vec<Value>,
    pub view: Option<Vec<DrawCmd>>,
    pub watches: Vec<(String, String)>,
    pub error: Option<String>,
}

/// Evaluate one Lua 5.4 script card in a clean sandboxed VM with an instruction
/// limit so accidental infinite loops never freeze the studio UI.
pub fn eval_lua_card(
    code: &str,
    inputs: &[Value],
    out_count: usize,
    has_view: bool,
) -> LuaEvalResult {
    let mut result = LuaEvalResult {
        outputs: vec![Value::Float(0.0); out_count],
        view: if has_view { Some(Vec::new()) } else { None },
        watches: Vec::new(),
        error: None,
    };

    // Safe standard libraries (math, string, table, utf8 — no os/io filesystem escapes).
    let libs = StdLib::MATH | StdLib::STRING | StdLib::TABLE | StdLib::UTF8;
    let lua = match Lua::new_with(libs, mlua::LuaOptions::default()) {
        Ok(l) => l,
        Err(e) => {
            result.error = Some(format!("Lua VM init failed: {}", e));
            return result;
        }
    };

    // Guard against accidental infinite loops (50,000 VM instructions max per tick).
    let steps = Rc::new(RefCell::new(0u32));
    let steps_hook = steps.clone();
    lua.set_hook(
        HookTriggers::new().every_nth_instruction(1000),
        move |_, _| {
            let mut s = steps_hook.borrow_mut();
            *s += 1000;
            if *s > 50_000 {
                Err(mlua::Error::RuntimeError(
                    "Script exceeded instruction limit (infinite loop guard)".into(),
                ))
            } else {
                Ok(mlua::VmState::Continue)
            }
        },
    );

    let mut run = || -> mlua::Result<()> {
        let globals = lua.globals();

        // Populate 1-indexed `inp` table.
        let inp_tbl = lua.create_table()?;
        for (i, val) in inputs.iter().enumerate() {
            let lv = match val {
                Value::Float(f) => LuaValue::Number(*f),
                Value::Int(n) => LuaValue::Integer(*n),
                Value::Bool(b) => LuaValue::Boolean(*b),
                Value::String(s) => LuaValue::String(lua.create_string(s)?),
                Value::Trigger(n) => LuaValue::Integer(*n as i64),
                Value::View(_) => LuaValue::Nil,
            };
            inp_tbl.set(i + 1, lv)?;
        }
        globals.set("inp", inp_tbl)?;

        // `out` table for returning output values.
        let out_tbl = lua.create_table()?;
        globals.set("out", out_tbl.clone())?;

        // `watch(name, val)` helper that shows live readouts in the card footer.
        let watches = Rc::new(RefCell::new(Vec::<(String, String)>::new()));
        let w_ref = watches.clone();
        let watch_fn = lua.create_function(move |_, (name, val): (String, LuaValue)| {
            let formatted = match val {
                LuaValue::Nil => "nil".into(),
                LuaValue::Boolean(b) => b.to_string(),
                LuaValue::Integer(i) => i.to_string(),
                LuaValue::Number(f) => format!("{:.4}", f),
                LuaValue::String(s) => s.to_str().map(|x| x.to_string()).unwrap_or_default(),
                _ => "<object>".into(),
            };
            let mut list = w_ref.borrow_mut();
            if let Some(existing) = list.iter_mut().find(|(k, _)| k == &name) {
                existing.1 = formatted;
            } else if list.len() < 8 {
                list.push((name, formatted));
            }
            Ok(())
        })?;
        globals.set("watch", watch_fn)?;

        // Execute user script body.
        lua.load(code).exec()?;

        // If `draw(v)` exists and view pin is enabled, run it with our vector canvas sink.
        if has_view {
            if let Ok(draw_fn) = globals.get::<mlua::Function>("draw") {
                let sink = Rc::new(RefCell::new(CanvasSink::default()));
                let ud = lua.create_userdata(LuaCanvas(sink.clone()))?;
                draw_fn.call::<()>(ud)?;
                result.view = Some(sink.borrow().cmds.clone());
            }
        }

        // Read back 1-indexed `out` values.
        for i in 0..out_count {
            let lv: LuaValue = out_tbl.get(i + 1)?;
            result.outputs[i] = match lv {
                LuaValue::Number(f) => Value::Float(f),
                LuaValue::Integer(n) => Value::Int(n),
                LuaValue::Boolean(b) => Value::Bool(b),
                LuaValue::String(s) => Value::String(s.to_str().map(|x| x.to_string()).unwrap_or_default()),
                _ => Value::Float(0.0),
            };
        }

        result.watches = watches.borrow().clone();
        Ok(())
    };

    if let Err(err) = run() {
        result.error = Some(err.to_string());
    }
    result
}
