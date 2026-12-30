use super::*;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

#[derive(Default, Clone, Copy)]
pub struct Sample {
    pub ram: Option<u64>,
    pub cpu: Option<f32>,
    pub tps: Option<f32>,
    pub mspt: Option<f32>,
    target: Option<f32>,
    spark: bool,
    spark_times: bool,
}

fn number(s: &str) -> Option<f32> {
    let n = s
        .trim_start_matches(|c: char| !c.is_ascii_digit())
        .split(|c: char| !c.is_ascii_digit() && c != '.')
        .next()?
        .parse::<f32>()
        .ok()?;
    n.is_finite().then_some(n)
}
impl Sample {
    pub(super) fn parse(&mut self, msg: &str) {
        let line = msg.to_ascii_lowercase();
        let s = line.trim();
        if s.contains("tps from last") || s.contains("tps from the last") {
            self.tps = s.rsplit_once(':').and_then(|(_, v)| number(v));
            self.spark = self.tps.is_none();
        } else if self.spark && !s.is_empty() {
            self.spark = false;
            if let Some(n) = number(s.trim_start_matches("[⚡]")) {
                self.tps = Some(n);
            }
        }
        if s.contains("tick durations") && (s.contains("median") || s.contains("med/")) {
            self.spark_times = true;
        } else if self.spark_times && !s.is_empty() {
            self.spark_times = false;
            self.mspt = s.split('/').nth(1).and_then(number);
        }
        if let Some((_, v)) = s.split_once("target tick rate:") {
            self.target = number(v);
            self.tps = self
                .target
                .zip(self.mspt)
                .map(|(target, ms)| target.min(1000.0 / ms.max(0.001)))
                .or(self.target);
        }
        for key in [
            "average tick time:",
            "average tick time is",
            "average time per tick is",
            "mean tick time:",
            "average time per tick:",
            "mspt:",
            "average tick duration:",
        ] {
            if let Some((_, v)) = s.split_once(key) {
                self.mspt = number(v);
                self.tps = self
                    .mspt
                    .map(|ms| (1000.0 / ms.max(0.001)).min(self.target.unwrap_or(20.)));
            }
        }
        for key in ["mean tps:", "tps: "] {
            if let Some((_, v)) = s.split_once(key) {
                self.tps = number(v);
            }
        }
    }
}
pub(super) fn monitor(cfg: ServerCfg, h: Arc<Handle>, done: std::sync::mpsc::Receiver<()>) {
    let mut sys = System::new();
    let mut last = Instant::now();
    while done
        .recv_timeout(Duration::from_secs(2))
        .is_err_and(|e| e == std::sync::mpsc::RecvTimeoutError::Timeout)
    {
        let pid = h.pid.load(Ordering::Relaxed);
        if pid != 0 {
            let id = Pid::from_u32(pid);
            sys.refresh_processes_specifics(
                ProcessesToUpdate::Some(&[id]),
                true,
                ProcessRefreshKind::nothing().with_memory().with_cpu(),
            );
            if let Some(proc) = sys.process(id) {
                let mut m = h.metrics.lock().unwrap();
                m.ram = Some(proc.memory() / 1048576);
                m.cpu = Some(
                    proc.cpu_usage()
                        / std::thread::available_parallelism().map_or(1, usize::from) as f32,
                );
            }
        }
        if matches!(h.state(), State::Online) {
            if let Some(current) = load_cfg(&cfg.dir) {
                let mins = current.backup_interval_mins;
                if mins > 0 && last.elapsed().as_secs() >= 60 * u64::from(mins) {
                    backups::automatic(&current, &h, true);
                    last = Instant::now();
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn formats() {
        let mut m = Sample::default();
        for (line, tps) in [
            ("TPS from last 1m, 5m, 15m: *19.9, 20, 20", 19.9),
            ("Average tick time: 100.0 ms", 10.),
            ("Overall: Mean tick time: 20.3 ms. Mean TPS: 19.4", 19.4),
            ("Target tick rate: 10.0", 10.),
            ("Average time per tick: 25.0 ms", 10.),
            ("TPS from last 5s, 10s, 1m, 5m, 15m:", -1.),
            ("  18.7, 19, 20", 18.7),
        ] {
            m.parse(line);
            assert_eq!(m.tps.unwrap_or(-1.), tps, "{line}");
        }
        assert_eq!(m.mspt, Some(25.));
        m.parse("Tick durations (min/medIAN/95%ile/max ms) from last 10s, 1m:");
        m.parse("  2.2/3.6/4.2/5.1; 2.5/3.7/4.1/6.0");
        assert_eq!(m.mspt, Some(3.6));
    }
}
