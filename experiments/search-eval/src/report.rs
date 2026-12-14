//! results.csv, report.md and the console summary.

use crate::eval::{Evaluation, MethodInfo, Row};
use crate::queries::{ABSENT, TYPES};
use crate::score::Weighted;
use std::fmt::Write;

/// Where the run came from, for the report header.
#[derive(Clone, Debug, Default)]
pub struct ReportInfo {
    pub library_path: String,
    pub library_name: String,
    pub library_hash: String,
    pub library_tracks: usize,
    pub library_albums: usize,
    pub library_artists: usize,
    pub absent_path: Option<String>,
    pub absent_usable: usize,
    pub commit: Option<String>,
    pub command: String,
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

fn opt(n: Option<usize>) -> String {
    n.map_or(String::new(), |n| n.to_string())
}

pub fn csv(ev: &Evaluation) -> String {
    let mut out = String::from(
        "seed,method,section,target,query_type,weight,query,raw_rank,adjusted_rank,display_rank,gain,\
         artists_shown,albums_shown,tracks_shown,micros,first_shown,failed\n",
    );
    for r in &ev.rows {
        let _ = writeln!(
            out,
            "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
            r.seed,
            quote(&r.method),
            quote(r.section.as_str()),
            quote(&r.target),
            quote(r.query_type),
            r.weight,
            quote(&r.query),
            opt(r.ranks.raw),
            opt(r.ranks.adjusted),
            opt(r.ranks.display),
            r.gain,
            r.artists_shown,
            r.albums_shown,
            r.tracks_shown,
            r.micros,
            quote(&r.first_shown),
            r.failed,
        );
    }
    out
}

/// A method's score over a set of rows.
fn weighted<'a>(rows: impl Iterator<Item = &'a Row>) -> Weighted {
    let mut w = Weighted::default();
    for r in rows {
        w.add(f64::from(r.weight), r.gain);
    }
    w
}

fn rows_of<'a>(ev: &'a Evaluation, method: &'a str) -> impl Iterator<Item = &'a Row> {
    ev.rows.iter().filter(move |r| r.method == method)
}

#[derive(Clone, Debug)]
pub struct Summary {
    pub name: String,
    /// Overall score of each seed, in the order of the seeds.
    pub per_seed: Vec<f64>,
    pub mean: f64,
    pub min: f64,
    pub max: f64,
    pub errors: usize,
}

/// Methods by overall score, best first (equal scores keep the registry order).
pub fn summaries(ev: &Evaluation) -> Vec<Summary> {
    let mut out: Vec<Summary> = ev
        .methods
        .iter()
        .map(|m| {
            let per_seed: Vec<f64> = ev
                .options
                .seeds
                .iter()
                .map(|s| weighted(rows_of(ev, &m.name).filter(|r| r.seed == *s)).mean())
                .collect();
            let mean = per_seed.iter().sum::<f64>() / per_seed.len().max(1) as f64;
            Summary {
                name: m.name.clone(),
                min: per_seed.iter().copied().fold(f64::INFINITY, f64::min),
                max: per_seed.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                per_seed,
                mean,
                errors: m.errors,
            }
        })
        .collect();
    out.sort_by(|a, b| b.mean.total_cmp(&a.mean));
    out
}

fn pct(x: f64) -> String {
    format!("{:.1}", x * 100.0)
}

fn cell(s: &str) -> String {
    let flat: String = s
        .chars()
        .map(|c| {
            if c == '|' || c == '\n' || c == '\r' {
                ' '
            } else {
                c
            }
        })
        .collect();
    if flat.chars().count() > 48 {
        format!("{}...", flat.chars().take(45).collect::<String>())
    } else {
        flat
    }
}

fn table(headers: &[String], rows: &[Vec<String>]) -> String {
    let mut out = format!("| {} |\n", headers.join(" | "));
    out.push_str(&format!("|{}\n", "---|".repeat(headers.len())));
    for r in rows {
        out.push_str(&format!("| {} |\n", r.join(" | ")));
    }
    out
}

/// Query types present in the run, in table order, `absent` last.
fn type_names(ev: &Evaluation) -> Vec<&'static str> {
    TYPES
        .iter()
        .map(|t| t.name)
        .chain(std::iter::once(ABSENT))
        .filter(|name| ev.rows.iter().any(|r| r.query_type == *name))
        .collect()
}

fn human(bytes: u64) -> String {
    match bytes {
        0 => "-".to_owned(),
        b if b < 10_000 => format!("{b} B"),
        b if b < 10_000_000 => format!("{:.0} KB", b as f64 / 1e3),
        b => format!("{:.1} MB", b as f64 / 1e6),
    }
}

fn percentile(sorted: &[u64], p: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let i = ((sorted.len() as f64 * p).ceil() as usize).clamp(1, sorted.len()) - 1;
    sorted[i]
}

/// The verdict: the leader, and whether it clearly beats the rest.
pub struct Verdict {
    pub leader: String,
    /// Other methods the leader does not beat on every seed.
    pub tied: Vec<String>,
    pub line: String,
}

pub fn verdict(ev: &Evaluation) -> Option<Verdict> {
    let s = summaries(ev);
    let leader = s.first()?;
    let mut tied = Vec::new();
    for other in &s[1..] {
        let beats_everywhere = leader
            .per_seed
            .iter()
            .zip(&other.per_seed)
            .all(|(a, b)| a > b);
        if !beats_everywhere {
            tied.push(other.name.clone());
        }
    }
    let line = if s.len() == 1 {
        format!(
            "Best method: {} ({}%), the only one run.",
            leader.name,
            pct(leader.mean)
        )
    } else if tied.is_empty() {
        format!(
            "Best method: {} ({}% overall), ahead of every other method on all {} seeds (next: {}, {}%).",
            leader.name,
            pct(leader.mean),
            ev.options.seeds.len(),
            s[1].name,
            pct(s[1].mean)
        )
    } else {
        let tied_list: Vec<String> = tied
            .iter()
            .map(|n| {
                let o = s.iter().find(|x| &x.name == n).expect("summary");
                let wins = leader
                    .per_seed
                    .iter()
                    .zip(&o.per_seed)
                    .filter(|(a, b)| a > b)
                    .count();
                format!(
                    "{n} ({}%, leader ahead on {wins} of {} seeds)",
                    pct(o.mean),
                    ev.options.seeds.len()
                )
            })
            .collect();
        format!(
            "Best method: {} ({}% overall), tied with {}: the leader does not win every seed against them.",
            leader.name,
            pct(leader.mean),
            tied_list.join(", ")
        )
    };
    Some(Verdict {
        leader: leader.name.clone(),
        tied,
        line,
    })
}

fn comparison(ev: &Evaluation) -> String {
    let s = summaries(ev);
    if s.len() < 2 {
        return String::new();
    }
    let (a, b) = (&s[0], &s[1]);
    let diffs: Vec<f64> = a
        .per_seed
        .iter()
        .zip(&b.per_seed)
        .map(|(x, y)| x - y)
        .collect();
    let mean = diffs.iter().sum::<f64>() / diffs.len().max(1) as f64;
    let spread_a = a.max - a.min;
    let spread_b = b.max - b.min;
    let per_seed: Vec<String> = ev
        .options
        .seeds
        .iter()
        .zip(&diffs)
        .map(|(seed, d)| format!("seed {seed}: {:+.2}", d * 100.0))
        .collect();
    let all_positive = diffs.iter().all(|d| *d > 0.0);
    let verdict = if all_positive && mean > spread_a.max(spread_b) {
        "The leader wins on every seed and the gap is larger than the seed-to-seed spread of either method: a real difference."
    } else if all_positive {
        "The leader wins on every seed, but the gap is within the seed-to-seed spread of the scores: it is a small but consistent difference, so treat it as a weak preference."
    } else {
        "The leader does not win on every seed and the gap is within the seed-to-seed spread: the two are tied for this benchmark."
    };
    format!(
        "Top two, paired per seed: **{}** minus **{}** = {:+.2} points on average ({}). \
         Seed-to-seed spread (max - min): {:.2} points for the first, {:.2} for the second. {verdict}\n",
        a.name,
        b.name,
        mean * 100.0,
        per_seed.join(", "),
        spread_a * 100.0,
        spread_b * 100.0,
    )
}

pub fn markdown(ev: &Evaluation, info: &ReportInfo) -> String {
    let mut out = String::new();
    let sums = summaries(ev);
    let names: Vec<String> = ev.methods.iter().map(|m| m.name.clone()).collect();
    let types = type_names(ev);
    let o = &ev.options;
    let _ = writeln!(out, "# Search evaluation: {}\n", info.library_name);

    let _ = writeln!(out, "## Parameters\n");
    let _ = writeln!(out, "- command: `{}`", info.command);
    let _ = writeln!(
        out,
        "- library: `{}` ({} tracks, {} albums, {} artists), hash `{}`",
        info.library_path,
        info.library_tracks,
        info.library_albums,
        info.library_artists,
        info.library_hash
    );
    let _ = writeln!(
        out,
        "- absent names: {}",
        match &info.absent_path {
            Some(p) => format!(
                "`{p}` ({} usable, {} sampled per seed)",
                info.absent_usable, o.counts.absent
            ),
            None => "none".to_owned(),
        }
    );
    let _ = writeln!(
        out,
        "- seeds: {}; targets per seed: {} tracks, {} albums, {} artists",
        o.seeds
            .iter()
            .map(u64::to_string)
            .collect::<Vec<_>>()
            .join(", "),
        o.counts.tracks,
        o.counts.albums,
        o.counts.artists
    );
    let _ = writeln!(
        out,
        "- git commit: {}",
        info.commit.as_deref().unwrap_or("unknown")
    );
    let _ = writeln!(
        out,
        "- queries per method: {}",
        rows_of(ev, &names[0]).count()
    );
    let _ = writeln!(
        out,
        "- timings recorded: {}\n",
        if o.no_timings {
            "no (`--no-timings`)"
        } else {
            "yes"
        }
    );

    let _ = writeln!(out, "## Overall ranking\n");
    let _ = writeln!(
        out,
        "Mean over all queries of the gain, each query weighted by its type's weight. Per seed first, then mean, min and max over the seeds.\n"
    );
    let rows: Vec<Vec<String>> = sums
        .iter()
        .enumerate()
        .map(|(i, s)| {
            vec![
                (i + 1).to_string(),
                s.name.clone(),
                pct(s.mean),
                pct(s.min),
                pct(s.max),
                s.errors.to_string(),
            ]
        })
        .collect();
    out.push_str(&table(
        &["#", "method", "score %", "min %", "max %", "errors"].map(str::to_owned),
        &rows,
    ));
    let _ = writeln!(out, "\n{}", comparison(ev));

    let method_headers = |first: &[&str]| -> Vec<String> {
        first
            .iter()
            .map(|s| (*s).to_owned())
            .chain(names.iter().cloned())
            .collect()
    };

    let _ = writeln!(out, "## Mean gain by query type (%)\n");
    let _ = writeln!(
        out,
        "Gain: 1st 1.0, 2nd 0.7, 3rd 0.5, 4th 0.35, 5th 0.25, else 0, on the adjusted rank in the target's own section. Best of each row in bold.\n"
    );
    let mut rows = Vec::new();
    for ty in &types {
        let weight = ev
            .rows
            .iter()
            .find(|r| r.query_type == *ty)
            .map_or(0, |r| r.weight);
        let n = rows_of(ev, &names[0])
            .filter(|r| r.query_type == *ty)
            .count();
        let means: Vec<f64> = names
            .iter()
            .map(|m| weighted(rows_of(ev, m).filter(|r| r.query_type == *ty)).mean())
            .collect();
        let best = means.iter().copied().fold(f64::MIN, f64::max);
        let mut row = vec![(*ty).to_owned(), weight.to_string(), n.to_string()];
        row.extend(means.iter().map(|m| {
            if (*m - best).abs() < 1e-12 {
                format!("**{}**", pct(*m))
            } else {
                pct(*m)
            }
        }));
        rows.push(row);
    }
    let mut total = vec![
        "all (weighted)".to_owned(),
        String::new(),
        rows_of(ev, &names[0]).count().to_string(),
    ];
    total.extend(sums_in_order(&sums, &names).iter().map(|s| pct(s.mean)));
    rows.push(total);
    out.push_str(&table(
        &method_headers(&["query type", "weight", "n"]),
        &rows,
    ));

    let _ = writeln!(out, "\n## Found first / in the top 5 (%)\n");
    let _ = writeln!(
        out,
        "Share of queries where the target is first / within the first 5 of its section (adjusted rank).\n"
    );
    let mut rows = Vec::new();
    for ty in &types {
        let mut row = vec![(*ty).to_owned()];
        for m in &names {
            let all: Vec<&Row> = rows_of(ev, m).filter(|r| r.query_type == *ty).collect();
            let n = all.len().max(1) as f64;
            let first = all.iter().filter(|r| r.gain >= 1.0).count() as f64 / n;
            let top5 = all.iter().filter(|r| r.gain > 0.0).count() as f64 / n;
            row.push(format!("{} / {}", pct(first), pct(top5)));
        }
        rows.push(row);
    }
    out.push_str(&table(&method_headers(&["query type"]), &rows));

    let _ = writeln!(out, "\n## Weighted failures (% of the total weight lost)\n");
    let _ = writeln!(
        out,
        "Per query type, the weight a method lost (weight times one minus gain) as a share of all the weight of the run. A column adds up to 100 minus its overall score; the biggest numbers show where a method loses most.\n"
    );
    let mut rows = Vec::new();
    for ty in &types {
        let mut row = vec![(*ty).to_owned()];
        for m in &names {
            let total = weighted(rows_of(ev, m)).weight.max(1e-9);
            row.push(format!(
                "{:.2}",
                weighted(rows_of(ev, m).filter(|r| r.query_type == *ty)).lost() / total * 100.0
            ));
        }
        rows.push(row);
    }
    let mut total = vec!["**total lost**".to_owned()];
    total.extend(names.iter().map(|m| {
        let w = weighted(rows_of(ev, m));
        format!("{:.2}", w.lost() / w.weight.max(1e-9) * 100.0)
    }));
    rows.push(total);
    out.push_str(&table(&method_headers(&["query type"]), &rows));

    let _ = writeln!(out, "\n## Speed and footprint\n");
    let mut rows = Vec::new();
    for m in &ev.methods {
        let mut micros: Vec<u64> = rows_of(ev, &m.name).map(|r| r.micros).collect();
        micros.sort_unstable();
        let mean = micros.iter().sum::<u64>() as f64 / micros.len().max(1) as f64;
        rows.push(vec![
            m.name.clone(),
            format!("{:.1}", m.prepare_micros as f64 / 1000.0),
            format!("{mean:.0}"),
            percentile(&micros, 0.95).to_string(),
            micros.last().copied().unwrap_or(0).to_string(),
            format!(
                "{} ({})",
                human(m.footprint.bytes),
                if m.footprint.kind.is_empty() {
                    "-"
                } else {
                    m.footprint.kind
                }
            ),
        ]);
    }
    out.push_str(&table(
        &[
            "method",
            "prepare ms",
            "mean us/query",
            "p95 us",
            "max us",
            "footprint",
        ]
        .map(str::to_owned),
        &rows,
    ));
    for m in ev.methods.iter().filter(|m| m.prepare_error.is_some()) {
        let _ = writeln!(
            out,
            "\n**{} could not be prepared**: {}",
            m.name,
            m.prepare_error.as_deref().unwrap_or("")
        );
    }

    let _ = writeln!(out, "\n## Worst failures by method\n");
    let _ = writeln!(
        out,
        "The 10 queries that lost the most weight, with what the method showed first in the target's section.\n"
    );
    for m in &ev.methods {
        let mut failures: Vec<(usize, &Row)> = rows_of(ev, &m.name)
            .enumerate()
            .filter(|(_, r)| r.gain < 1.0 && r.section != crate::queries::Section::Absent)
            .collect();
        failures.sort_by(|(ia, a), (ib, b)| {
            let (la, lb) = (
                f64::from(a.weight) * (1.0 - a.gain),
                f64::from(b.weight) * (1.0 - b.gain),
            );
            lb.total_cmp(&la).then(ia.cmp(ib))
        });
        let _ = writeln!(out, "### {}\n", m.name);
        if failures.is_empty() {
            let _ = writeln!(out, "None.\n");
            continue;
        }
        let rows: Vec<Vec<String>> = failures
            .iter()
            .take(10)
            .map(|(_, r)| {
                vec![
                    r.seed.to_string(),
                    r.query_type.to_owned(),
                    format!("{:.1}", f64::from(r.weight) * (1.0 - r.gain)),
                    cell(&r.query),
                    format!("{} {}", r.section.as_str(), cell(&r.target)),
                    r.ranks
                        .adjusted
                        .map_or("not found".to_owned(), |a| format!("rank {}", a + 1)),
                    cell(&r.first_shown),
                ]
            })
            .collect();
        out.push_str(&table(
            &[
                "seed",
                "type",
                "lost",
                "query",
                "target",
                "result",
                "showed first",
            ]
            .map(str::to_owned),
            &rows,
        ));
        out.push('\n');
    }

    if types.contains(&ABSENT) {
        let _ = writeln!(out, "## Absent names\n");
        let _ = writeln!(
            out,
            "Names not in the library; success is showing nothing. Gain 1 when nothing is shown, else 0.\n"
        );
        let mut rows = Vec::new();
        for m in &ev.methods {
            let all: Vec<&Row> = rows_of(ev, &m.name)
                .filter(|r| r.query_type == ABSENT)
                .collect();
            let wrong: Vec<&&Row> = all.iter().filter(|r| r.gain < 1.0).collect();
            let items: usize = all
                .iter()
                .map(|r| r.artists_shown + r.albums_shown + r.tracks_shown)
                .sum();
            let examples: Vec<String> = wrong
                .iter()
                .take(3)
                .map(|r| format!("{} -> {}", cell(&r.query), cell(&r.first_shown)))
                .collect();
            rows.push(vec![
                m.name.clone(),
                all.len().to_string(),
                wrong.len().to_string(),
                pct(wrong.len() as f64 / all.len().max(1) as f64),
                items.to_string(),
                examples.join("; "),
            ]);
        }
        out.push_str(&table(
            &[
                "method",
                "queries",
                "wrongly shown",
                "% wrong",
                "items shown",
                "examples",
            ]
            .map(str::to_owned),
            &rows,
        ));
        out.push('\n');
    }

    let _ = writeln!(out, "## Best method\n");
    match verdict(ev) {
        Some(v) => {
            let _ = writeln!(out, "{}", v.line);
        }
        None => {
            let _ = writeln!(out, "No method was run.");
        }
    }
    out
}

fn sums_in_order<'a>(sums: &'a [Summary], names: &[String]) -> Vec<&'a Summary> {
    names
        .iter()
        .filter_map(|n| sums.iter().find(|s| &s.name == n))
        .collect()
}

/// The overall table, for the terminal.
pub fn console(ev: &Evaluation) -> String {
    let sums = summaries(ev);
    let width = sums.iter().map(|s| s.name.len()).max().unwrap_or(6).max(6);
    let mut out = format!(
        "{:<width$}  {:>8} {:>8} {:>8} {:>7}\n",
        "method", "score %", "min %", "max %", "errors"
    );
    for s in &sums {
        let _ = writeln!(
            out,
            "{:<width$}  {:>8} {:>8} {:>8} {:>7}",
            s.name,
            pct(s.mean),
            pct(s.min),
            pct(s.max),
            s.errors
        );
    }
    if let Some(v) = verdict(ev) {
        let _ = writeln!(out, "\n{}", v.line);
    }
    out
}

/// A method's row of info, by name.
pub fn info_of<'a>(ev: &'a Evaluation, name: &str) -> Option<&'a MethodInfo> {
    ev.methods.iter().find(|m| m.name == name)
}
