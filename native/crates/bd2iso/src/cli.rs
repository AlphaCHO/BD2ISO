use job::{Operation, Request};
use std::{
    ffi::OsString,
    io::{self, Write},
    path::{Path, PathBuf},
    time::Instant,
};

const USAGE: &str = "BD2ISO [folder] | --help | --license | --inspect <folder> | --build <folder> <file.iso> [--label <text>] | --verify <folder> <file.iso> [--label <text>]";
const LICENSE: &str = include_str!("../../../../LICENSE");

fn quote(s: &str) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < ' ' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}
fn array(values: &[String]) -> String {
    format!(
        "[{}]",
        values
            .iter()
            .map(|s| quote(s))
            .collect::<Vec<_>>()
            .join(",")
    )
}
fn path(p: &Path) -> String {
    quote(&p.to_string_lossy())
}
pub fn dispatch(args: &[OsString]) -> i32 {
    let (exit, response) = match run(args) {
        Ok(json) => (0, json),
        Err(e) => (1, format!("{{\"ok\":false,\"error\":{}}}", quote(&e))),
    };
    let _ = writeln!(io::stdout().lock(), "{response}");
    exit
}
fn run(args: &[OsString]) -> Result<String, String> {
    let mode = args[0].to_str().unwrap_or_default();
    match mode {
        "--help" if args.len() == 1 => {
            return Ok(format!("{{\"ok\":true,\"usage\":{}}}", quote(USAGE)));
        }
        "--license" if args.len() == 1 => {
            return Ok(format!(
                r#"{{"ok":true,"spdx":{},"license":{}}}"#,
                quote(env!("CARGO_PKG_LICENSE")),
                quote(LICENSE)
            ));
        }
        "--inspect" if args.len() == 2 => {}
        "--build" | "--verify" if args.len() == 3 || (args.len() == 5 && args[3] == "--label") => {}
        _ => return Err(USAGE.into()),
    }
    let disc = disc::scan(Path::new(&args[1]))?;
    let default = disc.titles.first().map_or("", |title| &title.name);
    let files = disc.entries.iter().filter(|e| !e.is_dir).count();
    let bytes = job::source_bytes(&disc);
    if mode == "--inspect" {
        let titles = disc
            .titles
            .iter()
            .map(|t| {
                format!(
                    r#"{{"language":{},"name":{},"source":{}}}"#,
                    quote(&t.lang),
                    quote(&t.name),
                    quote(&t.source)
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        let size = job::layout(&disc, default)
            .map(|v| v.size().to_string())
            .unwrap_or("null".into());
        return Ok(format!(
            r#"{{"ok":true,"root":{},"files":{files},"bytes":{bytes},"certificate":{},"excluded":{},"titles":[{titles}],"label":{},"filename":{},"warnings":{},"errors":{},"label_valid":{},"iso_bytes":{size}}}"#,
            path(&disc.root),
            disc.certificate,
            array(&disc.excluded),
            quote(default),
            quote(&disc::suggest_filename(default)),
            array(&disc.warnings),
            array(&disc.errors),
            udf_write::validate_label(default).is_ok()
        ));
    }
    let label = if args.len() == 5 {
        args[4].to_str().ok_or("Invalid label.")?
    } else {
        default
    }
    .to_string();
    let output = std::path::absolute(PathBuf::from(&args[2])).map_err(|e| e.to_string())?;
    let full = mode == "--verify";
    let req = Request {
        disc,
        label,
        output,
        operation: if full {
            Operation::Verify
        } else {
            Operation::Create
        },
    };
    let mut last = Instant::now();
    let mut phase = "";
    let status = job::run(&req, |p| {
        if phase != p.phase || last.elapsed().as_secs() >= 2 {
            last = Instant::now();
            phase = p.phase;
            let _ = writeln!(
                io::stderr().lock(),
                "{} {} / {} {}",
                phase,
                p.done,
                p.total,
                p.path
            );
        }
        true
    });
    let log = status.log.as_deref().map(path).unwrap_or("null".to_owned());
    let preallocated = status
        .preallocated
        .map_or("null", |v| if v { "true" } else { "false" });
    let verification = if full {
        "byte-for-byte"
    } else {
        "sha256-blocks"
    };
    let times = status
        .timings_ms
        .iter()
        .map(|(phase, ms)| format!("{}:{ms}", quote(phase)))
        .collect::<Vec<_>>()
        .join(",");
    match status.result {
        Ok(size) => Ok(format!(
            r#"{{"ok":true,"file":{},"files":{files},"source_bytes":{bytes},"iso_bytes":{size},"label":{},"udf":"2.50","full_compare":{full},"verification":"{verification}","preallocated":{preallocated},"timings_ms":{{{times}}},"log":{log}}}"#,
            path(&req.output),
            quote(&req.label)
        )),
        Err(mut error) => {
            if let Some(p) = status.pending {
                error.push_str(&format!(" Unpublished file: {}", p.path().display()))
            }
            if log != "null" {
                error.push_str(&format!(" Log: {log}"))
            }
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn quote_unicode_and_controls() {
        assert_eq!(super::quote("汉字\r\n\"\\\0"), r#""汉字\r\n\"\\\u0000""#);
    }
}
