use serde::{Deserialize, Serialize};

/// Data types carried on schematic pins and wires.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PinType {
    Float,
    Int,
    Bool,
    String,
    Trigger,
    View,
    Audio,
    Poly,
    Midi,
    Any,
}

impl PinType {
    pub fn short_label(self) -> &'static str {
        match self {
            PinType::Float => "F",
            PinType::Int => "I",
            PinType::Bool => "B",
            PinType::String => "S",
            PinType::Trigger => "T",
            PinType::View => "V",
            PinType::Audio => "~",
            PinType::Poly => "W",
            PinType::Midi => "M",
            PinType::Any => "*",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            PinType::Float => "Float",
            PinType::Int => "Int",
            PinType::Bool => "Bool",
            PinType::String => "String",
            PinType::Trigger => "Trigger",
            PinType::View => "View",
            PinType::Audio => "Audio Mono (Blue)",
            PinType::Poly => "Audio Poly 8v (White)",
            PinType::Midi => "MIDI (Red)",
            PinType::Any => "Any",
        }
    }

    /// RGB color for connector badges and wires (FlowStone-inspired semantic palette).
    pub fn rgb(self) -> [u8; 3] {
        match self {
            PinType::Float => [56, 178, 76],    // Green
            PinType::Int => [44, 152, 92],      // Deep green
            PinType::Bool => [88, 196, 108],    // Bright green
            PinType::String => [102, 187, 106], // Leaf green
            PinType::Trigger => [138, 210, 74], // Lime trigger
            PinType::View => [230, 196, 46],    // Yellow view/graphics
            PinType::Audio => [58, 152, 246],   // Electric Blue mono DSP stream
            PinType::Poly => [234, 240, 248],   // Crisp White polyphonic DSP stream
            PinType::Midi => [226, 72, 76],     // Vivid Red MIDI events
            PinType::Any => [170, 176, 188],    // Neutral silver
        }
    }

    /// Whether an output of type `self` can connect to an input of type `target`.
    pub fn compatible_with(self, target: PinType) -> bool {
        if self == target || self == PinType::Any || target == PinType::Any {
            return true;
        }
        // Implicit numeric & control coercions (keeps wiring frictionless).
        matches!(
            (self, target),
            (PinType::Float, PinType::Int)
                | (PinType::Int, PinType::Float)
                | (PinType::Bool, PinType::Int)
                | (PinType::Bool, PinType::Float)
                | (PinType::Int, PinType::Bool)
                | (PinType::Float, PinType::Bool)
                | (PinType::Float, PinType::String)
                | (PinType::Int, PinType::String)
                | (PinType::Bool, PinType::String)
                | (PinType::String, PinType::Float)
                | (PinType::String, PinType::Int)
                | (PinType::Bool, PinType::Trigger)
                | (PinType::Float, PinType::Trigger)
                | (PinType::Int, PinType::Trigger)
                | (PinType::String, PinType::Trigger)
        )
    }
}

/// Vector drawing commands produced by a Lua Script Card's `draw(v)` callback
/// and rendered live inside any connected `DisplayWindow` node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DrawCmd {
    Clear {
        color: String,
    },
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: String,
        fill: bool,
        stroke: f32,
    },
    RoundRect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        color: String,
        fill: bool,
        stroke: f32,
    },
    Circle {
        cx: f32,
        cy: f32,
        r: f32,
        color: String,
        fill: bool,
        stroke: f32,
    },
    Line {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        width: f32,
        color: String,
    },
    Arc {
        cx: f32,
        cy: f32,
        r: f32,
        start_deg: f32,
        end_deg: f32,
        width: f32,
        color: String,
    },
    Text {
        x: f32,
        y: f32,
        text: String,
        size: f32,
        color: String,
        center: bool,
    },
}

/// Runtime value carried across pins and stored in live probes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Value {
    Float(f64),
    Int(i64),
    Bool(bool),
    String(String),
    Trigger(u64), // monotonic pulse sequence counter
    View(Vec<DrawCmd>),
}

impl Default for Value {
    fn default() -> Self {
        Value::Float(0.0)
    }
}

impl Value {
    pub fn default_for(ty: PinType) -> Self {
        match ty {
            PinType::Float | PinType::Any => Value::Float(0.0),
            PinType::Int => Value::Int(0),
            PinType::Bool => Value::Bool(false),
            PinType::String => Value::String(String::new()),
            PinType::Trigger => Value::Trigger(0),
            PinType::View => Value::View(Vec::new()),
            PinType::Audio | PinType::Poly => Value::Float(0.0),
            PinType::Midi => Value::Int(0),
        }
    }

    pub fn as_f64(&self) -> f64 {
        match self {
            Value::Float(v) => *v,
            Value::Int(v) => *v as f64,
            Value::Bool(b) => {
                if *b {
                    1.0
                } else {
                    0.0
                }
            }
            Value::String(s) => s.trim().parse::<f64>().unwrap_or(0.0),
            Value::Trigger(n) => *n as f64,
            Value::View(_) => 0.0,
        }
    }

    pub fn as_i64(&self) -> i64 {
        match self {
            Value::Int(v) => *v,
            Value::Float(v) => v.round() as i64,
            Value::Bool(b) => i64::from(*b),
            Value::String(s) => s.trim().parse::<i64>().unwrap_or(0),
            Value::Trigger(n) => *n as i64,
            Value::View(_) => 0,
        }
    }

    pub fn as_bool(&self) -> bool {
        match self {
            Value::Bool(b) => *b,
            Value::Int(v) => *v != 0,
            Value::Float(v) => v.abs() > f64::EPSILON,
            Value::String(s) => matches!(s.trim().to_ascii_lowercase().as_str(), "1" | "true" | "on" | "yes"),
            Value::Trigger(n) => *n > 0,
            Value::View(cmds) => !cmds.is_empty(),
        }
    }

    pub fn as_string(&self) -> String {
        match self {
            Value::String(s) => s.clone(),
            Value::Float(v) => format!("{:.3}", v),
            Value::Int(v) => v.to_string(),
            Value::Bool(b) => {
                if *b {
                    "True".to_string()
                } else {
                    "False".to_string()
                }
            }
            Value::Trigger(n) => format!("trig#{}", n),
            Value::View(cmds) => format!("<View: {} cmds>", cmds.len()),
        }
    }

    pub fn trigger_seq(&self) -> u64 {
        match self {
            Value::Trigger(n) => *n,
            _ => 0,
        }
    }
}

/// Toolbox categories for browsing and filtering components.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Category {
    Gui,
    Io,
    Audio,
    Maths,
    Flow,
    Code,
    Module,
    Debug,
}

impl Category {
    pub const ALL: &'static [Category] = &[
        Category::Gui,
        Category::Io,
        Category::Audio,
        Category::Maths,
        Category::Flow,
        Category::Code,
        Category::Module,
        Category::Debug,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Category::Gui => "GUI",
            Category::Io => "I/O",
            Category::Audio => "Audio",
            Category::Maths => "Maths",
            Category::Flow => "Flow",
            Category::Code => "Code",
            Category::Module => "Module",
            Category::Debug => "Debug",
        }
    }
}
