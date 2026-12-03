// 방사선·중성자·자기 원천(0)과 흡수(1)를 거친 칸에 더한다.
@group(0) @binding(0) var<storage, read> matT: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> cur: array<vec4<f32>>;
fn MT(m: i32, k: i32) -> vec4<f32> { return matT[m * MTW + k]; }
struct VO { @builtin(position) pos: vec4<f32>, @location(0) @interpolate(flat) s: vec4<f32>, @location(1) @interpolate(flat) a: vec4<f32> };
@vertex
fn vs(@builtin(vertex_index) vi: u32) -> VO {
  var o: VO; o.pos = vec4<f32>(2.0, 2.0, 0.5, 1.0); o.s = vec4<f32>(0.0); o.a = vec4<f32>(0.0);
  let b = i32(vi) * 8; let Q = cur[b + 1]; let mat = ri(Q.x); if (mat == 0) { return o; }
  let R = cur[b + 2]; let fl = ri(R.y); let P = cur[b];
  // 녹거나 끓은 재질은 원래 원소의 핵 성질을 쓴다 (녹은 우라늄도 계속 분열한다)
  var nm = mat; if ((mat == M_MOLTEN || mat == M_VAPOR) && Q.w > 0.5 && Q.w < 999.0) { nm = ri(Q.w); }
  let m8 = MT(nm, 8); let m9 = MT(nm, 9); let m11 = MT(mat, 11);
  let fis = (fl & F_FISS) != 0;
  var fer = 0.0; if (Q.y < m11.z) { fer = m11.y; }
  var mag = 0.0; if (fer >= 2.0) { mag = fer - 2.0; } else if (fer > 0.0 && R.z > 0.5) { mag = fer * 0.6; }
  let s = vec4<f32>(m8.w + select(0.0, 6.0, fis), m9.x + select(0.0, 16.0, fis), mag, 0.0) / 16.0;
  let a = vec4<f32>(m9.y, m9.z, m11.w, 0.0) / 16.0;
  if (dot(s, vec4<f32>(1.0)) + dot(a, vec4<f32>(1.0)) <= 0.0) { return o; }
  o.pos = vec4<f32>(P.x / f32(W) * 2.0 - 1.0, 1.0 - P.y / f32(H) * 2.0, 0.5, 1.0); o.s = s; o.a = a;
  return o;
}
struct F2 { @location(0) a: vec4<f32>, @location(1) b: vec4<f32> };
@fragment fn fs(i: VO) -> F2 { return F2(i.s, i.a); }
