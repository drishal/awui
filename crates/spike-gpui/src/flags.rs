// CLI flags for the spike. Parsed by hand; no arg library on purpose.
#[derive(Debug, Clone)]
pub struct Flags {
    /// Run the stream + loops for N seconds, print frame JSON, exit.
    pub bench: Option<f64>,
    /// Save a screenshot to this path, then exit.
    /// Save a screenshot to this path, then exit.
    pub shot: Option<String>,
    /// Scripted interaction before --shot: "flight" starts the queue flight,
    /// "drag" sends the effort thumb across the track.
    pub script: Option<String>,
    pub shot_after_ms: u64,
    /// Start with all motion off.
    pub reduced_motion: bool,
    /// Do not run the synthetic stream (steps 3+).
    pub no_stream: bool,
}

impl Flags {
    pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut f = Flags {
            bench: None,
            shot: None,
            shot_after_ms: 1500,
            script: None,
            reduced_motion: false,
            no_stream: false,
        };
        args.next(); // argv[0]
        while let Some(a) = args.next() {
            match a.as_str() {
                "--bench" => {
                    let v = args.next().ok_or("--bench needs seconds")?;
                    f.bench = Some(v.parse::<f64>().map_err(|_| "bad --bench value")?);
                }
                "--shot" => {
                    f.shot = Some(args.next().ok_or("--shot needs a path")?);
                }
                "--script" => {
                    let name = args.next().ok_or("--script needs flight|drag|collapse")?;
                    if name != "flight" && name != "drag" && name != "collapse" {
                        return Err("--script wants flight, drag or collapse".into());
                    }
                    f.script = Some(name);
                }
                "--shot-after" => {
                    let v = args.next().ok_or("--shot-after needs ms")?;
                    f.shot_after_ms = v.parse::<u64>().map_err(|_| "bad --shot-after value")?;
                }
                "--reduced-motion" => f.reduced_motion = true,
                "--no-stream" => f.no_stream = true,
                other => return Err(format!("unknown flag: {other}")),
            }
        }
        Ok(f)
    }
}
