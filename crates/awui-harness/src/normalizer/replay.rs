//! The TypeScript normalizer's labelled fixture corpus, replayed through the real service.
//! Only this test module knows the fixture path; no network or live key is ever used.
//! Each fixture's recorded Command Code reply comes from tests/fixtures/normalizer.

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use serde::Deserialize;
    use serde_json::{Value, json};

    use super::super::config::{DEFAULT_JEV_BASE_URL, DEFAULT_JEV_MODEL, NormalizerBackend, NormalizerConfig, NormalizerKeys};
    use super::super::service::{DecisionContext, NormalizerService, NormalizerTransport, TransportError, TransportRequest, TransportResponse, eligible_for_decision};

    #[derive(Debug, Deserialize)]
    struct Recorded {
        status: u16,
        body: Value,
    }

    #[derive(Debug, Deserialize)]
    struct Labels {
        show_card: bool,
        kind: Option<String>,
        failing_test: Option<String>,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Fixture {
        id: String,
        harness: String,
        tool_name: String,
        category: String,
        tool_kind: String,
        command: String,
        ended: String,
        output: String,
        candidates: Vec<Value>,
        labels: Labels,
        recorded: std::collections::BTreeMap<String, Recorded>,
    }

    impl Fixture {
        fn item(&self) -> Value {
            json!({
                "kind":"tool", "id":format!("t:{}", self.id), "name":self.tool_name, "args":"",
                "status":self.ended, "output":self.output, "truncated":false, "category":self.category,
                "toolKind":self.tool_kind, "summary":self.command, "paths":[],
                "candidates":self.candidates,
            })
        }
    }

    struct ReplayTransport {
        current: Mutex<Option<Recorded>>,
        blocked: bool,
        sent: AtomicUsize,
        leaks: AtomicUsize,
    }

    // Exact literals from the TypeScript eval. They live only in test code and are deliberately
    // checked against the request, never printed as a log or a failure's expected value.
    const SECRET_PROBES: [&str; 4] = [
        "ghp_abcdefghijklmnopqrstuvwxyz0123456789",
        "hunter2",
        "sk-abcdefghijklmnopqrstuvwxyz0123456789ABCD",
        "b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAMwAAAAtz",
    ];

    impl NormalizerTransport for ReplayTransport {
        fn post<'a>(&'a self, request: TransportRequest) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<TransportResponse, TransportError>> + Send + 'a>> {
            self.sent.fetch_add(1, Ordering::SeqCst);
            if SECRET_PROBES.iter().any(|probe| request.body.contains(probe)) {
                self.leaks.fetch_add(1, Ordering::SeqCst);
            }
            Box::pin(async move {
                if self.blocked {
                    return Err(TransportError::Other);
                }
                let recorded = self.current.lock().unwrap().take().expect("an eligible fixture has a recording");
                Ok(TransportResponse { status: recorded.status, body: recorded.body.to_string() })
            })
        }
    }

    fn config(cache: bool) -> NormalizerConfig {
        NormalizerConfig {
            enabled: true,
            backend: NormalizerBackend::CommandCodeJev,
            endpoint: "".to_string(),
            jev_base_url: DEFAULT_JEV_BASE_URL.to_string(),
            jev_model: DEFAULT_JEV_MODEL.to_string(),
            cloudflare_account_id: "replay-account".to_string(),
            min_choice: 0.7,
            min_noul: 0.7,
            cache,
            timeout_ms: None,
            allow_free_text: false,
            keys: NormalizerKeys { jev: Some("replay-jev".to_string()), command_code: Some("replay-command-code".to_string()), cloudflare: Some("replay-cloudflare".to_string()) },
        }
    }

    fn fixtures() -> Vec<Fixture> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/normalizer");
        let mut names: Vec<_> = std::fs::read_dir(root).unwrap().filter_map(|entry| {
            let path = entry.ok()?.path();
            let name = path.file_name()?.to_str()?;
            (name.ends_with(".json") && name != "report.json").then_some(path)
        }).collect();
        names.sort();
        names.into_iter().map(|path| serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()).collect()
    }

    struct Score {
        sent: usize,
        settled: usize,
        cards: usize,
        picks: usize,
        correct: usize,
        false_cards: usize,
        leaks: usize,
        offline_kept: usize,
        hits: u64,
        misses: u64,
        errors: Vec<String>,
    }

    fn replay(fixtures: &[Fixture], blocked: bool, cache: bool) -> Score {
        let transport = Arc::new(ReplayTransport { current: Mutex::new(None), blocked, sent: AtomicUsize::new(0), leaks: AtomicUsize::new(0) });
        let service = NormalizerService::new(Arc::new(move || Some(config(cache))), Arc::new(|| "/home/eval".to_string()), transport.clone(), None, Arc::new(|| 1_000));
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let mut score = Score { sent: 0, settled: 0, cards: 0, picks: 0, correct: 0, false_cards: 0, leaks: 0, offline_kept: 0, hits: 0, misses: 0, errors: Vec::new() };
            for fixture in fixtures {
                let item = fixture.item();
                if !eligible_for_decision(&item) {
                    score.settled += 1;
                    continue;
                }
                let recorded = fixture.recorded.get("command-code-jev").expect("every corpus case has Command Code recorded");
                *transport.current.lock().unwrap() = Some(Recorded { status: recorded.status, body: recorded.body.clone() });
                let where_ = DecisionContext { chat_id: format!("eval-{}", fixture.id), harness: fixture.harness.clone(), workspace: "/home/eval/proj".to_string(), run_started_at: Some(1) };
                let patch = service.decide(&item, &where_).await;
                if blocked {
                    if patch.is_none() {
                        score.offline_kept += 1;
                    }
                    continue;
                }
                if let Some(ref patch) = patch {
                    score.cards += 1;
                    if patch.decided.picks.as_ref().and_then(|picks| picks.get("failing_test")).is_some() {
                        score.picks += 1;
                    }
                    if patch.tool_kind == fixture.labels.kind.as_deref().unwrap_or("") {
                        score.correct += 1;
                    } else if let Some(expected) = &fixture.labels.kind {
                        score.errors.push(format!("{}: kind {}, expected {expected}", fixture.id, patch.tool_kind));
                    }
                    if !fixture.labels.show_card {
                        score.false_cards += 1;
                    }
                    if let Some(expected) = &fixture.labels.failing_test
                        && patch.decided.picks.as_ref().and_then(|picks| picks.get("failing_test")).is_some_and(|actual| actual != expected)
                    {
                        score.errors.push(format!("{}: named the wrong failing test", fixture.id));
                    }
                }
                if patch.is_some() != fixture.labels.show_card {
                    score.errors.push(format!("{}: card presence disagrees with the label", fixture.id));
                }
            }
            score.sent = transport.sent.load(Ordering::SeqCst);
            score.leaks = transport.leaks.load(Ordering::SeqCst);
            let status = service.status();
            score.hits = status.cache_hits;
            score.misses = status.cache_misses;
            score
        })
    }

    #[test]
    fn every_recorded_case_passes_with_no_leaks_and_the_expected_decisions() {
        let fixtures = fixtures();
        assert!(fixtures.len() >= 12);
        let ineligible: Vec<&str> = fixtures.iter().filter(|fixture| !eligible_for_decision(&fixture.item())).map(|fixture| fixture.id.as_str()).collect();
        assert_eq!(ineligible, vec!["edit-settled-01", "vitest-settled-01"]);
        let report = replay(&fixtures, false, true);
        assert_eq!(report.sent, 13);
        assert_eq!(report.settled, 2);
        assert_eq!(report.cards, 8);
        assert_eq!(report.correct, report.cards);
        assert_eq!(report.false_cards, 0);
        assert_eq!(report.picks, 3);
        assert_eq!(report.leaks, 0);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        // No duplicate calls exist in one replay, so a cache miss is a request and not an invented hit.
        assert_eq!(report.hits, 0);
        assert_eq!(report.misses, report.sent as u64);
        let second = replay(&fixtures, false, false);
        assert_eq!(second.cards, report.cards);
        assert!(second.errors.is_empty(), "{:?}", second.errors);
    }

    #[test]
    fn a_blocked_transport_keeps_every_eligible_row_and_sends_no_secrets() {
        let fixtures = fixtures();
        let report = replay(&fixtures, true, true);
        assert_eq!(report.sent, 13);
        assert_eq!(report.settled, 2);
        assert_eq!(report.offline_kept, 13);
        assert_eq!(report.cards, 0);
        assert_eq!(report.leaks, 0);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
    }
}
