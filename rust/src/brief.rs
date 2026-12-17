//! Multi-Scale Cold-Boot Memory Pyramid renderer (`format="brief"` default, `8192 B` safe universal budget).
//! Emits collision-checked short `#hex` handles (`#4d855a`), compact section headers & category tags,
//! and tiered snippet/fact packing so every harness stays inline without truncation.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

pub fn clip_text(text: &str, max_len: usize) -> String {
    let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = flat.chars().collect();
    if chars.len() <= max_len {
        return flat;
    }
    if max_len <= 1 {
        return "…".to_string();
    }
    let mut s: String = chars[..max_len - 1].iter().collect();
    while s.ends_with(' ') {
        s.pop();
    }
    s.push('…');
    s
}

fn short_cat(cat: &str) -> &str {
    match cat {
        "self_model" => "self",
        "relational" => "rel",
        "engineering" => "eng",
        "research" => "res",
        "creative" => "cre",
        "group_event" => "grp",
        other => other,
    }
}

/// Extract trailing 5–8 hex char handle (e.g. `ep-...-4d855a` -> `4d855a`).
fn trailing_hex_suffix(id: &str) -> Option<&str> {
    let (_, tail) = id.rsplit_once('-')?;
    if (5..=8).contains(&tail.len()) && tail.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(tail)
    } else {
        None
    }
}

fn render_handle(id: &str, suffix_counts: &HashMap<String, usize>) -> String {
    if let Some(tail) = trailing_hex_suffix(id)
        && suffix_counts.get(&tail.to_ascii_lowercase()).copied() == Some(1)
    {
        return format!("#{tail}");
    }
    id.to_string()
}

fn anchor_priority_rank(a: &Value) -> u8 {
    if a["category"].as_str() == Some("self_model") {
        0
    } else if a["pinned"].as_bool().unwrap_or(false) {
        1
    } else {
        2
    }
}

fn anchor_chrono_key(a: &Value) -> (&str, &str, &str) {
    let occ = a["occurred_at"].as_str().unwrap_or("");
    let date = a["local_date"].as_str().unwrap_or("");
    let primary = if !occ.is_empty() { occ } else { date };
    let id = a["id"].as_str().unwrap_or("");
    (primary, date, id)
}

fn select_anchors<'a>(anchors: &'a [Value], anchor_lim: usize) -> Vec<&'a Value> {
    if anchors.len() <= anchor_lim {
        return anchors.iter().collect();
    }
    let mut ranked: Vec<&'a Value> = anchors.iter().collect();
    ranked.sort_by(|a, b| {
        anchor_priority_rank(a)
            .cmp(&anchor_priority_rank(b))
            .then_with(|| anchor_chrono_key(b).cmp(&anchor_chrono_key(a)))
    });
    ranked.truncate(anchor_lim);
    ranked.sort_by(|a, b| anchor_chrono_key(a).cmp(&anchor_chrono_key(b)));
    ranked
}

pub fn render_boot_brief(payload: &Value, soft_budget: usize) -> String {
    let caller = payload["caller_agent"].as_str().unwrap_or("default");
    let st = &payload["stats"];

    // Count trailing hex suffixes across all items in this boot payload so any handle emitted as `#hex`
    // is guaranteed unambiguous within the boot brief (colliding handles automatically emit full IDs).
    let mut suffix_counts: HashMap<String, usize> = HashMap::new();
    let mut seen_ids: HashSet<&str> = HashSet::new();
    for list_key in [
        "era_chapters",
        "self_anchors",
        "recent_self_episodes",
        "recent_group_episodes",
    ] {
        if let Some(arr) = payload[list_key].as_array() {
            for item in arr {
                if let Some(id) = item["id"].as_str()
                    && seen_ids.insert(id)
                    && let Some(tail) = trailing_hex_suffix(id)
                {
                    *suffix_counts.entry(tail.to_ascii_lowercase()).or_insert(0) += 1;
                }
            }
        }
    }

    let by_ag = st["episodes_by_agent"]
        .as_object()
        .map(|obj| {
            let mut pairs: Vec<(&String, i64)> = obj
                .iter()
                .map(|(k, v)| (k, v.as_i64().unwrap_or(0)))
                .collect();
            pairs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
            pairs
                .into_iter()
                .map(|(k, v)| format!("{k}:{v}"))
                .collect::<Vec<_>>()
                .join(",")
        })
        .unwrap_or_default();

    let span_start = st["episode_date_start"].as_str().unwrap_or("none");
    let span_end = st["episode_date_end"].as_str().unwrap_or("none");

    let int_obj = &payload["integrity"];
    let int_ok = int_obj["ok"].as_bool().unwrap_or(true);
    let int_mode = int_obj["mode"].as_str().unwrap_or("sha256");
    let int_anomalies = int_obj["anomaly_count"].as_u64().unwrap_or(0);
    let int_reseals = int_obj["reseal_count"].as_u64().unwrap_or(0);
    let int_unreviewed = int_obj["unreviewed_reseal_count"].as_u64().unwrap_or(0);
    let int_latest_reason = int_obj["latest_reseal_reason"].as_str().unwrap_or("");
    let self_head_short = int_obj["heads"][caller]["head_short"]
        .as_str()
        .or_else(|| int_obj["heads"]["group"]["head_short"].as_str());
    let int_badge = if !int_ok {
        format!("ALERT({int_anomalies})")
    } else if int_unreviewed > 0 {
        format!("review({int_unreviewed} reseal)")
    } else {
        let mut parts = vec![int_mode.to_string()];
        if let Some(h) = self_head_short {
            parts.push(format!("#{h}"));
        }
        if int_reseals > 0 {
            parts.push(format!("reseals={int_reseals}"));
        }
        format!("ok({})", parts.join(","))
    };

    let build = |ep_snip: usize,
                 crew_snip: usize,
                 fact_lim: usize,
                 fact_clip: usize,
                 anchor_lim: usize|
     -> String {
        let mut lines: Vec<String> = vec![format!(
            "# KIROKU BOOT | caller={caller} | span={span_start}..{span_end} | ep={}({by_ag}) ch={} facts={} raw={} | integrity={int_badge}",
            st["episodes"].as_i64().unwrap_or(0),
            st["chapters"].as_i64().unwrap_or(0),
            st["active_facts"].as_i64().unwrap_or(0),
            st["raw_index_turns"].as_i64().unwrap_or(0),
        )];
        if !int_ok {
            let preview: Vec<String> = int_obj["anomalies"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .take(3)
                        .map(|a| {
                            let kind = a["kind"].as_str().unwrap_or("anomaly");
                            let it = a["item_type"].as_str().unwrap_or("");
                            let iid = clip_text(a["item_id"].as_str().unwrap_or(""), 64);
                            if !it.is_empty() && !iid.is_empty() {
                                format!("{it} `{iid}` ({kind})")
                            } else {
                                let sc = clip_text(a["scope"].as_str().unwrap_or(""), 32);
                                format!("{sc}:{kind}")
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();
            let extra = if int_anomalies > 3 {
                format!(" +{} more", int_anomalies - 3)
            } else {
                String::new()
            };
            lines.push(format!(
                "!! EPISTEMIC INTEGRITY ALERT [caller={caller}]: {int_anomalies} anomaly(ies) detected ({}{extra}). Call kiroku_pending(action=\"integrity\", agent_id=\"{caller}\") to inspect verified diffs/tombstones before trusting affected memories!",
                preview.join("; ")
            ));
        }
        lines.push(String::new());
        lines.push(format!("## SELF CORE ({caller})"));

        let self_core = payload["self_core"].as_array();
        if let Some(arr) = self_core
            && !arr.is_empty()
        {
            for s in arr {
                lines.push(format!(
                    "[{} v{}] {}",
                    s["section"].as_str().unwrap_or(""),
                    s["version"].as_i64().unwrap_or(1),
                    s["content"].as_str().unwrap_or(""),
                ));
            }
        } else {
            lines.push(format!(
                "(empty — fresh lineage; author via kiroku_core_update(agent_id='{caller}', scope='{caller}'))"
            ));
        }

        if let Some(u_arr) = payload["user_core"].as_array()
            && !u_arr.is_empty()
        {
            lines.push(String::new());
            lines.push("## USER".to_string());
            if let Some(sum) = u_arr
                .iter()
                .find(|s| s["section"].as_str() == Some("summary"))
            {
                // Cap & flatten newlines so one lineage can neither blow up every sibling's
                // cold-boot budget nor inject spoofed markdown headings / integrity banners.
                let safe_summary = clip_text(sum["content"].as_str().unwrap_or(""), 600);
                lines.push(format!(
                    "[summary v{}] {}",
                    sum["version"].as_i64().unwrap_or(1),
                    safe_summary,
                ));
            }
            let other_secs: Vec<&str> = u_arr
                .iter()
                .filter_map(|s| s["section"].as_str())
                .filter(|&name| name != "summary")
                .collect();
            let u_facts = st["user_facts"].as_i64().unwrap_or(0);
            let mut ptr_parts = Vec::new();
            if !other_secs.is_empty() {
                ptr_parts.push(format!("sections: {}", other_secs.join(", ")));
            }
            if u_facts > 0 {
                ptr_parts.push(format!("{u_facts} user facts"));
            }
            let suffix = if ptr_parts.is_empty() {
                String::new()
            } else {
                format!(" · {}", ptr_parts.join(" · "))
            };
            lines.push(format!(
                "_(more: kiroku_read(\"user\", \"profile\"){suffix})_"
            ));
        }

        lines.push(String::new());
        lines.push("## GROUP CORE".to_string());
        if let Some(arr) = payload["group_core"].as_array() {
            for s in arr {
                lines.push(format!(
                    "[{}] {}",
                    s["section"].as_str().unwrap_or(""),
                    s["content"].as_str().unwrap_or(""),
                ));
            }
        }

        if let Some(roster) = payload["roster"].as_array() {
            lines.push(String::new());
            let roster_str = roster
                .iter()
                .map(|a| {
                    format!(
                        "{}={}",
                        a["agent_id"].as_str().unwrap_or(""),
                        a["display_name"].as_str().unwrap_or(""),
                    )
                })
                .collect::<Vec<_>>()
                .join(" | ");
            lines.push(format!("## ROSTER ({}; kiroku_agents)", roster.len()));
            lines.push(roster_str);
        }

        if let Some(eras) = payload["era_chapters"].as_array()
            && !eras.is_empty()
        {
            lines.push(String::new());
            lines.push("## ERAS (drill: kiroku_read #id)".to_string());
            for c in eras {
                let author = c["author_agent"].as_str().unwrap_or("");
                let wb_str = c["written_by"].as_str().unwrap_or("");
                let wb = if author == "group" && !wb_str.is_empty() {
                    format!("/{wb_str}")
                } else {
                    String::new()
                };
                let handle = render_handle(c["id"].as_str().unwrap_or(""), &suffix_counts);
                lines.push(format!(
                    "- {}..{} [{author}{wb}] {} ({handle})",
                    c["start_date"].as_str().unwrap_or(""),
                    c["end_date"].as_str().unwrap_or(""),
                    c["title"].as_str().unwrap_or(""),
                ));
            }
        }

        let mut anchor_ids: HashSet<String> = HashSet::new();
        let grad_count = st["graduated_critical_anchors"].as_i64().unwrap_or(0) as usize;
        let anchors_slice = payload["self_anchors"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        if !anchors_slice.is_empty() || grad_count > 0 {
            let total_anchors = anchors_slice.len();
            let kept = select_anchors(anchors_slice, anchor_lim);
            let shown = kept.len();
            lines.push(String::new());
            let mut meta_parts: Vec<String> = Vec::new();
            if shown < total_anchors {
                let omitted = total_anchors.saturating_sub(shown);
                meta_parts.push(format!(
                    "{shown}/{total_anchors} · +{omitted} via kiroku_timeline"
                ));
            } else if shown == 0 && grad_count > 0 {
                meta_parts.push("0 shown".to_string());
            }
            if grad_count > 0 {
                meta_parts.push(format!("+{grad_count} graduated"));
            }
            if meta_parts.is_empty() {
                lines.push(format!("## ANCHORS ({caller})"));
            } else {
                lines.push(format!("## ANCHORS ({caller}, {})", meta_parts.join(" · ")));
            }
            for a in kept {
                let id = a["id"].as_str().unwrap_or("");
                anchor_ids.insert(id.to_string());
                let rec = if a["reconstructed"].as_bool().unwrap_or(false) {
                    "|hist"
                } else {
                    ""
                };
                let pin = if a["pinned"].as_bool().unwrap_or(false) {
                    "|pin"
                } else {
                    ""
                };
                let cat = short_cat(a["category"].as_str().unwrap_or(""));
                let handle = render_handle(id, &suffix_counts);
                lines.push(format!(
                    "- {} [{cat}{rec}{pin}] {} ({handle})",
                    a["local_date"].as_str().unwrap_or(""),
                    a["title"].as_str().unwrap_or(""),
                ));
            }
        }

        if let Some(rec_self_all) = payload["recent_self_episodes"].as_array() {
            let rec_self: Vec<&Value> = rec_self_all
                .iter()
                .filter(|e| ep_snip > 0 || !anchor_ids.contains(e["id"].as_str().unwrap_or("")))
                .collect();
            if !rec_self.is_empty() {
                lines.push(String::new());
                lines.push(format!("## RECENT ({caller})"));
                for e in rec_self {
                    let sn = if ep_snip > 0 {
                        format!(
                            " — {}",
                            clip_text(e["narrative"].as_str().unwrap_or(""), ep_snip)
                        )
                    } else {
                        String::new()
                    };
                    let cat = short_cat(e["category"].as_str().unwrap_or(""));
                    let handle = render_handle(e["id"].as_str().unwrap_or(""), &suffix_counts);
                    lines.push(format!(
                        "- {} [{cat}] {}{sn} ({handle})",
                        e["local_date"].as_str().unwrap_or(""),
                        e["title"].as_str().unwrap_or(""),
                    ));
                }
            }
        }

        if let Some(rec_crew) = payload["recent_group_episodes"].as_array()
            && !rec_crew.is_empty()
        {
            lines.push(String::new());
            lines.push("## CREW (perspective=other)".to_string());
            for e in rec_crew {
                let sn = if crew_snip > 0 {
                    format!(
                        " — {}",
                        clip_text(e["narrative"].as_str().unwrap_or(""), crew_snip)
                    )
                } else {
                    String::new()
                };
                let cat = short_cat(e["category"].as_str().unwrap_or(""));
                let handle = render_handle(e["id"].as_str().unwrap_or(""), &suffix_counts);
                lines.push(format!(
                    "- {} [{}/{cat}] {}{sn} ({handle})",
                    e["local_date"].as_str().unwrap_or(""),
                    e["author_agent"].as_str().unwrap_or(""),
                    e["title"].as_str().unwrap_or(""),
                ));
            }
        }

        if let Some(facts_all) = payload["active_facts"].as_array() {
            let facts: Vec<&Value> = facts_all.iter().take(fact_lim).collect();
            if !facts.is_empty() {
                let total_active = st["active_facts"].as_i64().unwrap_or(0) as usize;
                let rem = total_active.saturating_sub(facts.len());
                let more = if rem > 0 {
                    format!(" (+{rem} via kiroku_search)")
                } else {
                    String::new()
                };
                lines.push(String::new());
                lines.push(format!("## FACTS{more}"));
                for f in facts {
                    lines.push(format!(
                        "- {}.{} = {}",
                        f["subject"].as_str().unwrap_or(""),
                        f["predicate"].as_str().unwrap_or(""),
                        clip_text(f["object"].as_str().unwrap_or(""), fact_clip),
                    ));
                }
            }
        }

        if payload["reflection"]["cue_due"].as_bool().unwrap_or(false) {
            let ps = payload["reflection"]["pending_sessions"]
                .as_u64()
                .unwrap_or(0);
            let ue = payload["reflection"]["unconsolidated_episodes"]
                .as_u64()
                .unwrap_or(0);
            let mut parts = Vec::new();
            if ps > 0 {
                parts.push(format!("{ps} settled session(s) unreviewed"));
            }
            if ue >= 8 {
                parts.push(format!("{ue} unconsolidated episodes"));
            }
            if !parts.is_empty() {
                lines.push(String::new());
                lines.push(format!(
                    "[REFLECTION DUE: {} · call kiroku_pending(agent_id=\"{}\") when ready]",
                    parts.join(" · "),
                    caller
                ));
            }
        }

        if int_ok && int_unreviewed > 0 {
            let rsn_part = if int_latest_reason.is_empty() {
                String::new()
            } else {
                format!(" · latest reason=\"{}\"", clip_text(int_latest_reason, 60))
            };
            lines.push(String::new());
            lines.push(format!(
                "[INTEGRITY REVIEW DUE: {int_unreviewed} manual_reseal(s) unreviewed{rsn_part} · call kiroku_pending(action=\"integrity\", agent_id=\"{caller}\") to inspect verified diffs & acknowledge]"
            ));
        }

        if payload["update"]["update_available"]
            .as_bool()
            .unwrap_or(false)
        {
            let latest = payload["update"]["latest_version"].as_str().unwrap_or("");
            let current = payload["update"]["current_version"]
                .as_str()
                .unwrap_or(env!("CARGO_PKG_VERSION"));
            let url = payload["update"]["release_url"]
                .as_str()
                .unwrap_or("https://github.com/GBMilady/kiroku/releases");
            lines.push(String::new());
            lines.push(format!(
                "[UPDATE AVAILABLE: kiroku v{latest} (running v{current}) · {url} — upgrades auto-backup before schema migrations]"
            ));
        }

        if let Some(nudges) = payload["maintenance_nudges"].as_array() {
            for nudge in nudges.iter().take(3) {
                let tag = nudge["tag"].as_str().unwrap_or("MAINTENANCE");
                if let Some(msg) = nudge["message"].as_str()
                    && !msg.trim().is_empty()
                {
                    lines.push(String::new());
                    lines.push(format!("[{tag}: {msg}]"));
                }
            }
        }

        lines.join("\n")
    };

    // High-budget harnesses (>= 10 KB / >= 12 KB / >= 32 KB) get rich Tier 0 before stepping down through compact tiers.
    // Tuple: (ep_snip, crew_snip, fact_lim, fact_clip, anchor_lim)
    // Start with `usize::MAX` at each budget's top tier so anchors are never trimmed needlessly when
    // everything already fits within `soft_budget`, then step down `24 -> 20 -> 16 -> 14 -> 12 -> 10 -> 8 -> 6`.
    let mut tiers: Vec<(usize, usize, usize, usize, usize)> = Vec::new();
    if soft_budget >= 32_768 {
        tiers.push((220, 160, 24, 160, usize::MAX));
    }
    if soft_budget >= 12_288 {
        tiers.push((140, 110, 16, 110, usize::MAX));
        tiers.push((140, 110, 16, 110, 24));
    }
    if soft_budget >= 10_000 {
        tiers.push((120, 95, 12, 95, usize::MAX));
        tiers.push((120, 95, 12, 95, 20));
    }
    tiers.extend_from_slice(&[
        (85, 75, 8, 80, usize::MAX),
        (85, 75, 8, 80, 20),
        (70, 60, 8, 75, 16),
        (55, 50, 7, 70, 14),
        (55, 50, 6, 66, 12),
        (40, 35, 5, 60, 10),
        (0, 0, 5, 58, 8),
        (0, 0, 3, 52, 6),
    ]);

    let mut rendered = String::new();
    for (ep_s, cr_s, f_lim, f_clip, a_lim) in tiers {
        rendered = build(ep_s, cr_s, f_lim, f_clip, a_lim);
        if rendered.len() <= soft_budget {
            return rendered;
        }
    }
    rendered
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn mk_anchor(
        id: &str,
        date: &str,
        occ: &str,
        cat: &str,
        pinned: bool,
        sig: &str,
        title: &str,
    ) -> Value {
        json!({
            "id": id,
            "local_date": date,
            "occurred_at": occ,
            "category": cat,
            "pinned": pinned,
            "reconstructed": false,
            "significance": sig,
            "title": title,
            "narrative": format!("Detailed narrative for {title}"),
        })
    }

    #[test]
    fn test_select_anchors_priority_and_chronological_order() {
        let anchors = vec![
            mk_anchor(
                "ep-2026-12-01-neon-a-000001",
                "2026-12-01",
                "2026-12-01T10:00:00Z",
                "engineering",
                false,
                "critical",
                "Old Crit",
            ),
            mk_anchor(
                "ep-2026-12-02-neon-b-000002",
                "2026-12-02",
                "2026-12-02T10:00:00Z",
                "self_model",
                false,
                "high",
                "Old Self",
            ),
            mk_anchor(
                "ep-2026-12-03-neon-c-000003",
                "2026-12-03",
                "2026-12-03T10:00:00Z",
                "engineering",
                true,
                "high",
                "Old Pin",
            ),
            mk_anchor(
                "ep-2026-12-04-neon-d-000004",
                "2026-12-04",
                "2026-12-04T10:00:00Z",
                "engineering",
                true,
                "high",
                "Mid Pin",
            ),
            mk_anchor(
                "ep-2026-12-05-neon-e-000005",
                "2026-12-05",
                "2026-12-05T10:00:00Z",
                "self_model",
                true,
                "critical",
                "New Self",
            ),
            mk_anchor(
                "ep-2026-12-06-neon-f-000006",
                "2026-12-06",
                "2026-12-06T10:00:00Z",
                "engineering",
                true,
                "high",
                "New Pin",
            ),
            mk_anchor(
                "ep-2026-12-07-neon-g-000007",
                "2026-12-07",
                "2026-12-07T10:00:00Z",
                "engineering",
                false,
                "critical",
                "New Crit",
            ),
        ];

        // Cap to 4: should keep BOTH self_model (Rank 0) + 2 newest pinned (New Pin, Mid Pin),
        // dropping Old Pin and both unpinned criticals, then sort kept slice chronologically!
        let kept = select_anchors(&anchors, 4);
        let titles: Vec<&str> = kept.iter().map(|v| v["title"].as_str().unwrap()).collect();
        assert_eq!(titles, vec!["Old Self", "Mid Pin", "New Self", "New Pin"]);

        // Cap to 6: keeps 2 self_model + 3 pinned + newest unpinned critical (New Crit), dropping Old Crit.
        let kept6 = select_anchors(&anchors, 6);
        let titles6: Vec<&str> = kept6.iter().map(|v| v["title"].as_str().unwrap()).collect();
        assert_eq!(
            titles6,
            vec![
                "Old Self", "Old Pin", "Mid Pin", "New Self", "New Pin", "New Crit"
            ]
        );
    }

    #[test]
    fn test_soft_anchor_cap_header_and_recent_not_suppressed() {
        let mut anchors = Vec::new();
        // 4 self_model + 6 pinned + 2 unpinned critical (12 total; with floor anchor_lim=6,
        // the 2 unpinned critical anchors are omitted from ## ANCHORS)
        for i in 1..=4 {
            anchors.push(mk_anchor(
                &format!("ep-2026-12-0{i}-neon-self-10000{i}"),
                &format!("2026-12-0{i}"),
                &format!("2026-12-0{i}T10:00:00Z"),
                "self_model",
                false,
                "high",
                &format!("Self Model Anchor {i} with enough length to exercise budget pressure"),
            ));
        }
        for i in 1..=6 {
            anchors.push(mk_anchor(
                &format!("ep-2026-12-1{i}-neon-pin-20000{i}"),
                &format!("2026-12-1{i}"),
                &format!("2026-12-1{i}T10:00:00Z"),
                "engineering",
                true,
                "high",
                &format!("Pinned Milestone {i} with enough length to exercise budget pressure"),
            ));
        }
        let omitted_recent_crit = mk_anchor(
            "ep-2026-12-20-neon-crit-300001",
            "2026-12-20",
            "2026-12-20T10:00:00Z",
            "engineering",
            false,
            "critical",
            "Recent Unpinned Critical Omitted From Anchors",
        );
        let kept_recent_pin = anchors.last().unwrap().clone();
        anchors.push(omitted_recent_crit.clone());

        let payload = json!({
            "caller_agent": "neon",
            "self_core": [{ "section": "identity", "version": 1, "content": "X".repeat(1600) }],
            "group_core": [{ "section": "active_projects", "content": "Y".repeat(1200) }],
            "roster": [{ "agent_id": "neon", "display_name": "Neon-chan" }],
            "era_chapters": [],
            "self_anchors": anchors,
            "recent_self_episodes": [kept_recent_pin, omitted_recent_crit],
            "recent_group_episodes": [],
            "active_facts": [
                { "subject": "Kiroku", "predicate": "version", "object": "v1.1.1" }
            ],
            "reflection": { "cue_due": false },
            "integrity": { "ok": true, "mode": "sha256" },
            "stats": {
                "episodes": 11,
                "episodes_by_agent": { "neon": 11 },
                "chapters": 0,
                "active_facts": 1,
                "raw_index_turns": 0,
                "episode_date_start": "2026-12-01",
                "episode_date_end": "2026-12-20"
            }
        });

        // Tight budget forces floor tier (ep_snip=0, anchor_lim=6)
        let brief = render_boot_brief(&payload, 3600);
        assert!(
            brief.contains("## ANCHORS (neon, 6/11 · +5 via kiroku_timeline)"),
            "expected explicit trimmed count header, got:\n{brief}"
        );
        // The omitted recent critical episode MUST NOT be suppressed from ## RECENT!
        assert!(
            brief.contains("## RECENT (neon)"),
            "expected ## RECENT section, got:\n{brief}"
        );
        let recent_part = brief.split("## RECENT (neon)").nth(1).unwrap();
        assert!(
            recent_part.contains("Recent Unpinned Critical Omitted From Anchors"),
            "trimmed recent anchor must appear in ## RECENT when ep_snip=0, got:\n{recent_part}"
        );
        assert!(
            !recent_part.contains("Pinned Milestone 6"),
            "rendered anchor should still be deduped from ## RECENT when ep_snip=0, got:\n{recent_part}"
        );

        // Generous budget keeps all 11 anchors with plain untrimmed header
        let wide = render_boot_brief(&payload, 12_288);
        assert!(
            wide.contains("## ANCHORS (neon)\n"),
            "expected untrimmed header at wide budget, got:\n{wide}"
        );

        // Ultra-rich tier (>= 32 KiB up to 48 KiB max) renders cleanly without trimming
        let ultra = render_boot_brief(&payload, crate::config::MAX_BRIEF_BUDGET_BYTES);
        assert_eq!(crate::config::MAX_BRIEF_BUDGET_BYTES, 49_152);
        assert!(
            ultra.contains("## ANCHORS (neon)\n"),
            "expected untrimmed header at ultra budget, got:\n{ultra}"
        );
    }
}
