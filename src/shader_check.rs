// cargo test: GPU 없이 모든 WGSL 셰이더를 naga로 파싱·검증한다
#[cfg(test)]
mod tests {
    use eframe::wgpu::naga;
    #[test]
    fn shaders_validate() {
        let mut db = crate::mats::MatDb::load();
        crate::fx::extend_mats(&mut db);
        crate::du::add_mats(&mut db);
        let consts = db.wgsl_consts(crate::engine::GSW) + "const SOLID_COND: bool = true;\nconst SOLO_MARCH: bool = true;\nconst SOLO_MAX: u32 = 64u;\nconst EDGE_CAP: bool = true;\nconst WALL_KE: bool = true;\nconst WALL_S5: bool = false;\nconst WALL_FULL: bool = false;\nconst WALL_FRONT: bool = true;\nconst WALL_LB: f32 = 1.5;\nconst WALL_YREF: f32 = 0.27;\nconst NEW_EXJ: bool = true;\nconst SLOW_EXJ: f32 = 2.0;\nconst LED_DBG: bool = false;\nconst LED_FWD: bool = true;\nconst LJ_ABS: bool = false;\nconst CAV_NOHEAT: bool = false;\nconst SOFT_CAV: bool = true;\nconst CAV_R: f32 = 0.05;\nconst CAV_K: f32 = 1.0;\nconst CAV_V: f32 = 100.0;\nconst CAV_AX: f32 = 0.5;\nconst CAV_LAT: f32 = 0.3;\nconst LED_FWD_ALL: bool = false;\nconst LJ_REL_ALL: bool = false;\nconst ARM_SNAP: bool = false;\nconst ARM_OUT: bool = true;\nconst BIN_OVF: bool = true;\nconst PUSH_NOSE: bool = true;\nconst LED_PFWD: bool = true;\nconst FWD_SCAN: bool = true;\nconst DUCT_LED: bool = true;\nconst DUCT_LED_V: f32 = 500.0;\nconst WALL_HEAT: bool = true;\nconst VAPOR_STICK: bool = true;\nconst LATE_HEAT: bool = false;\nconst CRUSH_HEAT: bool = true;\nconst CRUSH_YSPLIT: bool = true;\nconst CRUSH_YSPLIT_ALL: bool = false;\nconst EDIAG: bool = false;\nconst COLL_DTE: bool = false;\nconst COLL_EX: bool = true;\nconst COLL_EX_LL: bool = false;\nconst COLL_EX_PIN: bool = false;\nconst COLL_EX_ANY: bool = false;\nconst DAMP_HEAT: bool = false;\nconst BOND_DHEAT: bool = false;\nconst DAMP_SPR: bool = false;\nconst COLL_EX_SOFT: bool = true;\nconst COLL_EX_OWN: bool = false;\nconst EDGE_HEAT: bool = true;\nconst EOV_SWEEP: bool = true;\nconst RIG_ONE: bool = true;\nconst EOV_ONE: bool = true;\nconst RIG_ONLYOV: bool = false;\nconst PUSH_SOFT: bool = true;\nconst MELT_PUSH: bool = true;\nconst LJ_SPLIT: bool = false;\nconst PSEP_BLOCK: bool = true;\nconst MOLTEN_HIT: bool = true;\nconst PUSH_RMAX: f32 = 0.1;\nconst EOV_W: f32 = 1.5;\nconst COLL_FDTE: bool = false;\nconst COLL_EX_HARD: bool = true;\nconst COLL_EX_HARDL: bool = false;\nconst EDGE_BODY: bool = true;\nconst EDGE_LIQ: bool = true;\nconst FAST_FRIC: bool = true;\nconst FAST_FRIC_ALL: bool = false;\nconst FAST_MU: f32 = 0.3;\nconst LL_CAP: bool = false;\nconst PIN_CAP: bool = true;\nconst EDGE_VSEP: f32 = 0.1;\nconst EDGE_STICK: bool = true;\nconst EDGE_SPONGE: bool = true;\nconst EDGE_SK: f32 = 0.5;\nconst YIELD_CHAIN: bool = false;\nconst ERODE: bool = true;\nconst ERODE_Y: f32 = 0.2;\nconst PSEP: bool = true;\nconst PSEP_R: f32 = 0.9;\nconst PSEP_K: f32 = 0.5;\nconst PSEP_MAX: f32 = 0.3;\nconst PG_BURST_LOCAL: bool = false;\nconst PLATE_MPM: bool = false;\nconst LSM_EXACT: bool = false;\nconst LSM_NOLED: bool = false;\nconst LSM_NOPAIR: bool = false;\nconst LSM_NOLOOSE: bool = false;\nconst LSM_KEFIX: bool = false;\nconst LSM_EBH: bool = false;\nconst LSM_PDBG: bool = false;\nconst LSM_FULL: bool = false;\nconst LSM_ONE: bool = false;\nconst LSM_KEX: bool = false;\nconst PLATE_MLOC: f32 = 1.0;\n" + include_str!("shaders/common.wgsl");
        for (name, src) in [
            ("bin", include_str!("shaders/bin.wgsl")), ("phys", include_str!("shaders/phys.wgsl")), ("shape", include_str!("shaders/shape.wgsl")),
            ("gsum", include_str!("shaders/gsum.wgsl")), ("heavy", include_str!("shaders/heavy.wgsl")), ("splat", include_str!("shaders/splat.wgsl")), ("field", include_str!("shaders/field.wgsl")),
            ("nsplat", include_str!("shaders/nsplat.wgsl")), ("draw", include_str!("shaders/draw.wgsl")), ("spawn", include_str!("shaders/spawn.wgsl")),
            ("fx", include_str!("shaders/fx.wgsl")), ("o2", include_str!("shaders/o2.wgsl")), ("fxdraw", include_str!("shaders/fxdraw.wgsl")),
            ("airwall", include_str!("shaders/airwall.wgsl")), ("gaswall", include_str!("shaders/gaswall.wgsl")), ("airtemp", include_str!("shaders/airtemp.wgsl")), ("airvap", include_str!("shaders/airvap.wgsl")), ("propgas", include_str!("shaders/propgas.wgsl")),
        ] {
            let full = consts.clone() + src;
            let m = naga::front::wgsl::parse_str(&full).unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(&full)));
            naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&m).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        }
    }
}
