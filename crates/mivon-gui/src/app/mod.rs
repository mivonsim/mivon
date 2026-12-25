//! Aplikasi root Mivon GUI 2.0.

pub mod application;
pub mod navigation;
pub mod session;
pub mod workspace;

pub use application::{
    CompileAction, FormalAction, FormatAction, GenerateAction, MivonApp, PauseAction,
    RestartAction, RunAction, SaveAction, StopAction, SynthAction, ThemeAction,
    TogglePaletteAction,
};
