// 재질 정보: assets/mats.json (tools/export_mats.js가 web/a_mats.js에서 만든다)
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone)]
pub struct Mat {
    pub id: usize,
    pub name: String,
    pub desc: String,
    pub kind: u32,
    pub c: [u8; 3],
    pub sym: Option<String>,
    pub z: Option<u32>,
    #[serde(default)]
    pub iso: bool,
    pub pin: bool,
    pub hp: f32,
    pub t0: f32,
}

#[derive(Deserialize, Clone)]
pub struct Tool {
    pub name: String,
    pub c: [u8; 3],
    pub desc: String,
    pub brush: bool,
}

#[derive(Deserialize, Clone)]
pub struct CatItem {
    pub m: Option<usize>,
    pub t: Option<String>,
}

#[derive(Deserialize, Clone)]
pub struct Cat {
    pub name: String,
    pub items: Vec<CatItem>,
}

#[derive(Deserialize)]
pub struct MatDb {
    #[serde(rename = "W")]
    pub w: u32,
    #[serde(rename = "H")]
    pub h: u32,
    #[serde(rename = "AMB")]
    pub amb: f32,
    #[serde(rename = "MTW")]
    pub mtw: usize,
    #[serde(rename = "SUB")]
    pub sub: u32,
    pub table: Vec<f32>,
    pub mats: Vec<Mat>,
    pub tools: BTreeMap<String, Tool>,
    pub cats: Vec<Cat>,
    pub ids: BTreeMap<String, usize>,
    pub el: BTreeMap<String, usize>,
}

pub const K_SOLID: u32 = 1;
pub const K_POWDER: u32 = 2;
pub const K_LIQUID: u32 = 3;
pub const K_GAS: u32 = 4;
pub const K_FIRE: u32 = 5;

impl MatDb {
    pub fn load() -> Self {
        serde_json::from_str(include_str!("../assets/mats.json")).expect("mats.json")
    }
    pub fn id(&self, k: &str) -> usize { self.ids[k] }
    /// 셰이더 앞에 붙일 상수들
    pub fn wgsl_consts(&self, gsw: u32) -> String {
        let mut s = format!("const W: i32 = {}; const H: i32 = {}; const GSW: i32 = {}; const NM: i32 = {}; const AMB: f32 = {:.3};\n", self.w, self.h, gsw, self.mats.len(), self.amb);
        for (k, v) in &self.ids { s += &format!("const M_{k}: i32 = {v};\n"); }
        for (k, v) in &self.el { s += &format!("const M_EL_{k}: i32 = {v};\n"); }
        s
    }
}
