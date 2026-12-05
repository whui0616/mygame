// 창 제목에 빌드한 커밋과 날짜를 넣는다: 받은 exe가 최신인지 사용자가 바로 알 수 있게
fn main() {
    let git = |a: &[&str]| std::process::Command::new("git").env("TZ", "Asia/Seoul").args(a).output().ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    let hash = git(&["rev-parse", "--short=7", "HEAD"]);
    let date = git(&["log", "-1", "--format=%cd", "--date=format-local:%m-%d %H:%M"]);
    println!("cargo:rustc-env=SHARDLAB_BUILD={}", if hash.is_empty() { "개발판".to_string() } else { format!("{hash} · {date}") });
    println!("cargo:rerun-if-changed=.git/HEAD");
    println!("cargo:rerun-if-changed=.git/logs/HEAD");
}
