// cargo test: GPU 없이 모든 WGSL 셰이더를 naga로 파싱·검증한다
#[cfg(test)]
mod tests {
    use eframe::wgpu::naga;
    #[test]
    fn shaders_validate() {
        let mut db = crate::mats::MatDb::load();
        crate::fx::extend_mats(&mut db);
        crate::du::add_mats(&mut db);
        let consts = db.wgsl_consts(crate::engine::GSW) + "const DUCT_LED: bool = true;\nconst WALL_HEAT: bool = true;\nconst SOLID_COND: bool = true;\nconst NEW_EXJ: bool = true;\nconst SLOW_EXJ: f32 = 2.0;\nconst LED_DBG: bool = false;\nconst LED_FWD: bool = true;\nconst ARM_SNAP: bool = true;\nconst PUSH_NOSE: bool = true;\nconst PLATE_MPM: bool = false;\nconst LSM_EXACT: bool = false;\nconst LSM_NOLED: bool = false;\nconst LSM_NOPAIR: bool = false;\nconst LSM_NOLOOSE: bool = false;\nconst LSM_KEFIX: bool = false;\nconst LSM_EBH: bool = false;\nconst LSM_PDBG: bool = false;\nconst LSM_FULL: bool = false;\nconst LSM_ONE: bool = false;\nconst LSM_KEX: bool = false;\nconst PLATE_MLOC: f32 = 1.0;\n" + include_str!("shaders/common.wgsl");
        for (name, src) in [
            ("bin", include_str!("shaders/bin.wgsl")), ("phys", include_str!("shaders/phys.wgsl")), ("shape", include_str!("shaders/shape.wgsl")),
            ("gsum", include_str!("shaders/gsum.wgsl")), ("splat", include_str!("shaders/splat.wgsl")), ("field", include_str!("shaders/field.wgsl")),
            ("nsplat", include_str!("shaders/nsplat.wgsl")), ("draw", include_str!("shaders/draw.wgsl")), ("spawn", include_str!("shaders/spawn.wgsl")),
            ("fx", include_str!("shaders/fx.wgsl")), ("o2", include_str!("shaders/o2.wgsl")), ("fxdraw", include_str!("shaders/fxdraw.wgsl")),
            ("airwall", include_str!("shaders/airwall.wgsl")), ("gaswall", include_str!("shaders/gaswall.wgsl")), ("airtemp", include_str!("shaders/airtemp.wgsl")), ("airvap", include_str!("shaders/airvap.wgsl")),
        ] {
            let full = consts.clone() + src;
            let m = naga::front::wgsl::parse_str(&full).unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(&full)));
            naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&m).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        }
    }
}
