// 공기 습기가 맺혀 물방울이 되기 (코어 몫. 수증기를 나르는 쪽은 airvap.rs).
// 공기 칸의 이슬점이 공기 온도보다 높으면(과포화) 포화를 넘는 수증기를 물 입자로 만든다.
// - 넘는 양이 물 입자 하나 질량 이상일 때만, 그 공기 칸의 빈 자리에 만든다. 질량은 spawn.wgsl이 그 칸 vpool에서 정수 µg로 가져간다
//   (그 사이 바람에 실려 가 모자라면 만들지 않는다: 질량이 생기지 않는다).
// - 잠열(L_VAP)은 물방울이 받는다: 공기 칸(깊이 1칸)의 열용량은 물 입자의 1/2000이라 공기에 주면 수천 도가 된다.
//   물방울은 100°C에 끓는 열(aux)을 품은 채 생기고, 대류·복사로 공기와 주변에 천천히 내준다 (에너지 보존).
// - 포화 수증기 양 = 지금 양 × es(공기 온도) / es(이슬점) (같은 부피·온도에서 수증기 밀도는 분압에 비례, Magnus 식).
use super::*;

fn es(t: f32) -> f32 { 611.2 * (17.62 * t / (243.12 + t)).exp() }

/// 한 번 읽을 때 칸 하나에서 만드는 물방울 수, 화면 전체 상한, 같은 칸에서 다시 만들기까지 프레임
const PER_CELL: usize = 2;
const PER_READ: usize = 128;
const COOLDOWN: u64 = 6;

impl Engine {
    /// 공기 마당을 새로 읽은 뒤 부른다 (air_read_poll)
    pub(super) fn condense(&mut self) {
        if !self.condense_on { return; }
        let (aw, ah) = (self.aw as usize, self.ah as usize);
        if self.rb.hum.len() != aw * ah || self.rb.air.len() != aw * ah { return; }
        let water = self.db.id("WATER");
        let mw = self.db.table_mass(water) as f64;   // g
        if mw <= 0.0 { return; }
        self.cond_last.resize(aw * ah, 0);
        let mut todo: Vec<(usize, usize)> = Vec::new();
        for i in 0..aw * ah {
            let [g, td] = self.rb.hum[i];
            let ta = self.rb.air[i][3];
            if (g as f64) < mw || td <= ta + 0.05 || self.frame_no < self.cond_last[i] + COOLDOWN { continue; }
            let sat = g as f64 * (es(ta.min(100.0)) / es(td)) as f64;
            let k = (((g as f64 - sat) / mw).floor() as usize).min(PER_CELL);
            if k > 0 { todo.push((i, k)); }
            if todo.len() >= PER_READ { break; }
        }
        if todo.is_empty() { return; }
        // 빈 자리 찾기: 마지막으로 읽은 입자 자리 (방금 만든 것도 표시)
        let (w, h) = (self.w as usize, self.h as usize);
        let mut occ = vec![false; w * h];
        for s in 0..self.rb.n {
            let q = self.rb.data[s * 8 + 1]; if q[0] < 0.5 { continue; }
            let p = self.rb.data[s * 8];
            if p[0] >= 0.0 && p[1] >= 0.0 && (p[0] as usize) < w && (p[1] as usize) < h { occ[p[1] as usize * w + p[0] as usize] = true; }
        }
        let ug = (mw * 1e6).round() as f32;
        let t0 = 100.0f32;
        let ci = 4.18f32;   // 물 입자 열용량 J/K (phys.wgsl heatC0)
        let mut made = 0;
        for (i, k) in todo {
            let (cx, cy) = (i % aw, i / aw);
            let ta = self.rb.air[i][3];
            // 잠열을 받아 공기 온도에서 100°C까지 데워지고, 남는 열은 aux(끓기 직전까지 모은 열)에 둔다. 끓을 만큼(L_VAP)은 넘지 않는다
            let heat = 2257.0f32;
            let warm = ((t0 - ta).max(0.0) * ci).min(heat);
            let (temp, aux) = if warm < heat { (t0, (heat - warm).min(heat * 0.98)) } else { (ta + heat / ci, 0.0) };
            let mut left = k;
            for j in 0..16 {
                if left == 0 { break; }
                let r = (self.rand() * 16.0) as usize;
                let (x, y) = (cx * 4 + (r + j) % 4, cy * 4 + ((r + j) / 4) % 4);
                if x >= w || y >= h || occ[y * w + x] { continue; }
                let Some(_) = self.spawn(x as f32 + 0.5, y as f32 + 0.5, water, SpawnOpt { temp: Some(temp), aux: Some(aux), ..Default::default() }) else { return; };
                let n = self.spawn_recs.len();
                self.spawn_recs[n - 4][1] = ug; self.spawn_recs[n - 4][2] = i as f32;
                occ[y * w + x] = true; left -= 1; made += 1;
            }
            self.cond_last[i] = self.frame_no;
        }
        if std::env::var("COND_DBG").is_ok() && made > 0 { eprintln!("condense f{} {} drops", self.frame_no, made); }
    }
}
