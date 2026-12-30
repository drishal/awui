//! The chat's measured Context window, token usage and model timing (`ContextRing.tsx`).
//! One model reads the open chat's live snapshot: no report belonging to another job and no artificial
//! percentage. The composer's ring and Active work's row share its drawing rule and open this dialog.

use awui_view::{context_insight, context_swatch::context_swatch, context_tone, sparkline, token_estimate, usage};
use rune::{Align, Color, El, LineCap, Path, Shape, TextStyle, col, el, row, text};
use serde_json::Value;

use crate::{State, dialog, icons, theme};
use crate::theme::Theme;

#[derive(Debug, Clone)]
pub struct ContextData {
    pub context: awui_api::ContextUsage,
    pub usage: Option<awui_api::SessionUsage>,
    pub history: Vec<awui_api::ContextPoint>,
    pub delegates: Option<context_insight::DelegatedUsageReport>,
    pub draft: Option<token_estimate::DraftSize>,
    pub compacting: bool,
    pub can_compact: bool,
}

impl ContextData {
    /// The exact snapshot the stream last admitted. A draft estimate is explicitly an estimate, not model output.
    pub fn from_value(value: &Value, draft: &str, _now: f64) -> Self {
        let context = value.get("context").cloned().and_then(|v| serde_json::from_value(v).ok());
        let usage_value: Option<awui_api::SessionUsage> = value.get("usage").cloned().and_then(|v| serde_json::from_value(v).ok());
        let tasks: Vec<awui_api::DelegatedTask> = value.get("delegated").cloned().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
        Self {
            context: context.clone().unwrap_or_default(),
            usage: usage_value,
            history: value.get("contextHistory").cloned().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default(),
            delegates: context_insight::delegated_usage(&tasks),
            draft: token_estimate::draft_size(draft, 0.0, context.as_ref().map(|c| usage::ContextUsage { tokens: c.tokens, window: c.window, percent: c.percent, categories: (!c.categories.is_empty()).then(|| c.categories.iter().map(|x| usage::ContextCategory { id: x.id.clone(), label: x.label.clone(), tokens: x.tokens }).collect()) }).as_ref()),
            compacting: value.get("status").and_then(Value::as_str) == Some("compacting"),
            can_compact: value.get("capabilities").and_then(|v| v.get("supportsCompact")).and_then(Value::as_bool).unwrap_or(false),
        }
    }

    /// An optional share, hidden until a real percent of at least 0.5 exists.
    pub fn share(&self) -> Option<f32> {
        Some(self.context.percent?.clamp(0.0, 100.0) as f32 / 100.0)
    }
    pub fn percent(&self) -> f64 { self.context.percent.unwrap_or(0.0).clamp(0.0,100.0) }
    pub fn ink(&self, t: &Theme) -> Color {
        match context_tone::context_tone(self.percent()) {
            context_tone::ContextTone::Ok => t.accent,
            context_tone::ContextTone::Warn => t.warn,
            context_tone::ContextTone::Danger => t.danger,
        }
    }
    pub fn meta(&self) -> String {
        let token = self.context.tokens.map(|n| format!("{} of ", compact(n))).unwrap_or_default();
        format!("{token}{} tokens", compact(self.context.window))
    }
    pub fn label(&self) -> String {
        let used = self.context.tokens.map(|n| format!(" · {} tokens used", compact(n))).unwrap_or_default();
        format!("Context used: {:.0}% of {}{}", self.percent().round(), compact(self.context.window), used)
    }
    fn capacity(&self) -> usage::ContextUsage {
        let cats = if self.context.categories.is_empty() { None } else { Some(self.context.categories.iter().map(|x| usage::ContextCategory { id:x.id.clone(),label:x.label.clone(),tokens:x.tokens }).collect()) };
        usage::ContextUsage { tokens:self.context.tokens,window:self.context.window,percent:self.context.percent,categories:cats }
    }
}

pub fn fallback_label(s: &State) -> Option<String> {
    let Some(context) = s.session.as_ref().and_then(|session| session.value.get("context")) else {
        return None;
    };
    let context: awui_view::context_panel::ContextUsage = serde_json::from_value(context.clone()).ok()?;
    awui_view::context_panel::usage_action(Some(&context)).map(|action| action.label)
}

/// The composer and the panel row both use this; Some no-percent produces no ring.
pub fn for_current(s: &State) -> Option<ContextData> {
    let mut data = s.context_data.clone()?;
    // Each redraw estimates a large current draft against the newest server figure, without changing either input.
    // Borrowed: the session value holds the whole chat, and this runs on every redraw.
    let current = ContextData::from_value(s.session.as_ref().map_or(&Value::Null, |session| &session.value), &s.draft.text, 0.0);
    data.draft = current.draft;
    Some(data)
}

pub fn data(s: &State) -> Option<&ContextData> {
    let data = s.context_data.as_ref()?;
    context_tone::has_context_figure(Some(&data.context)).then_some(data)
}

/// A header ring has no meaningful percentage of its own to show.
pub fn empty() -> ContextData {
    ContextData::from_value(&serde_json::json!({"context":{"percent":null,"window":null,"tokens":null}}), "", 0.0)
}

/// A cheap arc is decorative only: its accessible parent always carries the true percentage.
pub fn pie(data: &ContextData, t: &Theme, size: f32) -> El {
    pie_at(data, t, size, data.share().unwrap_or(0.0))
}

/// The pie drawn at `share` rather than the figure's own: the composer's ring sweeps through the shares between (`context_sweep`).
pub fn pie_at(data: &ContextData, t: &Theme, size: f32, share: f32) -> El {
    let pct = share.clamp(0.0,1.0) * 100.0;
    let ink = data.ink(t);
    let disc = if t.light { ink.alpha(0.2) } else { ink.alpha(0.29) };
    let mut shape = Shape::new().view_box(16.0,16.0).fill_svg("M8 1a7 7 0 1 1 0 14a7 7 0 1 1 0 -14Z", disc);
    let mix = usage::capacity_mix(&data.capacity());
    // Shares are percents, as `pct` is.
    let visible = |part: &usage::CapacityPart| usage::visible_share(part.share) as f32;
    let named: f32 = mix.categories.iter().map(|part| visible(part)).sum();
    let drawn = mix.categories.iter().fold(0.0f32, |share, part| visible(part).min(pct - share).max(0.0) + share);
    let mut start = 0.0;
    for (i, part) in mix.categories.iter().enumerate() {
        let part_share = visible(part) as f32;
        if part_share > 0.0 {
            shape = sector(shape, start, start + part_share, colour(&context_swatch(&part.id, i as f64), t));
            start += part_share;
        }
    }
    let rest = (pct - named).max(0.0);
    if rest > 0.0 { shape = sector(shape, named, named + rest, t.muted); }
    if drawn == 0.0 && rest == 0.0 { shape = sector(shape, 0.0, pct, ink); }
    let last = mix.categories.iter().enumerate().filter(|(_, part)| visible(part) > 0.0).last();
    let caption = match (last, rest > 0.0) {
        (_, true) => t.muted,
        (Some((index, part)), false) if drawn > 0.0 => colour(&context_swatch(&part.id, index as f64), t),
        _ => ink,
    };
    shape = meniscus(shape, drawn.min(pct), caption);
    el().key("context-pie").size(size,size).shape(shape)
}

/// An SVG/CSS-token category resolves to the same colour role in Rune's theme.
fn colour(token: &str, t: &Theme) -> Color {
    match token {
        "var(--muted-text)" => t.muted,
        "var(--thinking)" => t.thinking,
        "var(--brown)" | "var(--orange)" => t.orange,
        "var(--rare)" | "var(--warn)" => t.warn,
        "var(--info)" => t.info,
        "var(--ok)" => t.ok,
        "var(--text-2)" => t.text_2,
        _ => t.accent,
    }
}

/// One filled wedge of the r 7 disc from `start` to `end` percent, clockwise from the top. A wedge is
/// filled, not a 7 px stroke along r 3.5: the thick butt-capped arc rasterised as a fan of slivers.
fn sector(shape: Shape, start: f32, end: f32, colour: Color) -> Shape {
    let end = end.min(100.0);
    if end <= start { return shape; }
    if end - start >= 100.0 { return shape.fill_svg("M8 1a7 7 0 1 1 0 14a7 7 0 1 1 0 -14Z", colour); }
    let point = |p: f32| { let a = p / 100.0 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2; (8.0 + 7.0 * a.cos(), 8.0 + 7.0 * a.sin()) };
    let ((x0, y0), (x1, y1)) = (point(start), point(end));
    shape.fill_svg(&format!("M8 8L{x0:.4} {y0:.4}A7 7 0 {} 1 {x1:.4} {y1:.4}Z", if end - start > 50.0 { 1 } else { 0 }), colour)
}

/// The liquid endpoint is a small filled round cap at the last share, like the web's meniscus.
fn meniscus(shape: Shape, percent: f32, colour: Color) -> Shape {
    if percent <= 0.0 || percent >= 100.0 { return shape; }
    let angle = percent / 100.0 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
    let (x,y) = (8.0+3.5*angle.cos(),8.0+3.5*angle.sin());
    shape.fill_svg(&format!("M{x} {y}m-1.1 0a1.1 1.1 0 1 1 2.2 0a1.1 1.1 0 1 1 -2.2 0"),colour)
}

fn compact(n: f64) -> String { awui_view::usage::short_tokens(n) }
fn full(n: f64) -> String {
    let mut value=(n.round() as u64).to_string();
    let mut split=value.len().saturating_sub(3);
    while split>0 { value.insert(split,','); split=split.saturating_sub(3); }
    value
}
fn field_row(label: &str, value: String, t: &Theme) -> El {
    row().key(format!("usage-field-{label}")).w_full().min_h(26.0).center_y().gap(12.0)
        .child(text(label.to_string()).font(theme::small()).color(t.text_2).grow(1.0).min_w(0.0))
        .child(text(value).font(theme::mono_small()).color(t.text).align(Align::End))
}
fn section(t: &Theme, bare: bool, id: &str, title: &str, rows: El) -> El {
    // The island is one flat face: a part of the report there is outlined, not raised off it a second time.
    let fill = if bare { Color::TRANSPARENT } else { crate::context_ui::face(t) };
    col().key(format!("context-section-{id}")).w_full().padding(12.0).radius(12.0).fill(fill).border(1.0,t.hairline()).gap(8.0)
        .child(text(title.to_string()).font(theme::heading()).color(t.text_2)).child(rows)
}

fn context_section(data: &ContextData, s: &State, bare: bool) -> El {
    let t=&s.theme;
    let capacity=usage::capacity_mix(&data.capacity());
    let mut rows=col().w_full().gap(3.0);
    rows=rows.child(row().key("context-usage-head").w_full().gap(12.0).center_y()
        .child(pie(data,t,24.0))
        .child(col().grow(1.0).min_w(0.0).gap(1.0).child(text(format!("{:.0}%",data.percent().round())).font(TextStyle::new(22.0,600.0).lh(28.0)).color(data.ink(t)))
            .child(text("of context used").font(theme::label()).color(t.muted)))
        .child(text(data.meta()).font(theme::mono_small()).color(t.text_2))
        // Its glyph ends where the bar below does: the button's face reaches past the row, as the web's does.
        .child(crate::ui::icon_button("context-refresh",if s.context_refresh.is_some() {icons::RAYS} else {icons::REFRESH},"Refresh context",t.muted,t)
            .opacity(if s.context_refresh.is_some() {0.55} else {1.0}).mr(-7.0).on_press(refresh)));
    if data.compacting {
        rows=rows.child(text("Compacting context… The current size stays until the harness reports the new one.").key("compacting-context").font(theme::small()).color(t.warn).wrap());
    }
    if let Some(spark)=sparkline::sparkline(&data.history) {
        let mut shape=Shape::new().view_box(sparkline::SPARK_W as f32,sparkline::SPARK_H as f32);
        for pair in spark.points.windows(2) {
            let (start,end)=(&pair[0],&pair[1]);
            let line=Path::from_svg(&format!("M{} {} L{} {}",start.x,start.y,end.x,end.y));
            shape=shape.stroke_path(&line,1.4,LineCap::Round,data.ink(t));
        }
        let warn=Path::from_svg(&format!("M0 {} L{} {}",spark.warn_y,sparkline::SPARK_W,spark.warn_y));
        shape=shape.stroke_path(&warn,0.8,LineCap::Round,t.warn.alpha(0.6));
        rows=rows.child(el().key("context-sparkline").label(spark.label.clone()).role("img").w(sparkline::SPARK_W as f32).h(sparkline::SPARK_H as f32).child(el().size(sparkline::SPARK_W as f32,sparkline::SPARK_H as f32).shape(shape)));
        rows=rows.child(text(format!("Per turn · {}",spark.label)).font(theme::label()).color(t.muted).truncate());
    }
    rows=rows.child(row().w_full().h(8.0).radius(4.0).clip_rounded(4.0).fill(t.hover()).child(el().h(8.0).w_frac((capacity.filled_share/100.0) as f32).radius(4.0).fill(data.ink(t))));
    if let Some(free)=capacity.free_tokens { rows=rows.child(field_row("Free space",format!("{} tokens",compact(free)),t)); }
    for category in capacity.categories {
        rows=rows.child(field_row(&category.label,format!("{} tokens (estimated)",full(category.tokens)),t));
    }
    let expiry=data.usage.clone().unwrap_or_default();
    rows=rows.child(field_row("Cache",usage::cache_expiry(&usage::SessionUsage { prompt_cache_ttl_ms:expiry.prompt_cache_ttl_ms,prompt_cache_expires_at:expiry.prompt_cache_expires_at },s.wall_now()),t));
    if let Some(delegates)=&data.delegates {
        rows=rows.child(field_row("Delegates",format!("{} tokens · {} completed {} · {} cached input",full(delegates.tokens),delegates.children as u64,if delegates.children==1.0 {"child"} else {"children"},full(delegates.cached_input)),t));
    }
    if let Some(draft)=&data.draft {
        let warning=token_estimate::draft_warning(draft,data.can_compact).unwrap_or_default();
        rows=rows.child(text(format!("{} {}",token_estimate::draft_row(draft),warning)).key("draft-row").font(theme::small()).color(if draft.near {t.warn} else {t.muted}).wrap());
    }
    section(t,bare,"window","Context window",rows)
}

/// The answer to a refresh.
pub(crate) type RefreshReply = Result<(), String>;

/// Ask the harness for the figure again, and for its models, whose windows it is measured against. The new
/// reading arrives as the chat's own context event.
fn refresh(s: &mut State) {
    if s.context_refresh.is_some() { return; }
    let Some(session) = &s.session else { return };
    let (client, chat) = (session.chat_client(), session.chat_id.clone());
    let (tx, rx) = std::sync::mpsc::channel();
    s.context_refresh = Some(rx);
    std::thread::spawn(move || { let _ = tx.send(client.refresh_chat_models(&chat).map_err(|error| error.to_string())); });
}

/// The answer, once it is in: the button rests, and a failure is said. True when something changed.
pub(crate) fn receive_refresh(s: &mut State) -> bool {
    let Some(rx) = &s.context_refresh else { return false };
    let result = match rx.try_recv() {
        Ok(result) => result,
        Err(std::sync::mpsc::TryRecvError::Empty) => return false,
        Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("the request ended early".into()),
    };
    s.context_refresh = None;
    if let Err(error) = result {
        let now = s.now;
        s.toasts.push("context-refresh", &format!("Could not refresh the context: {error}"), crate::toasts::Kind::Danger, now);
    }
    true
}

fn usage_sections(data: &ContextData, t: &Theme, bare: bool) -> Vec<El> {
    let Some(usage)=&data.usage else { return Vec::new() };
    if usage.steps<=0.0 { return Vec::new() }
    let uncached=usage.input+usage.cache_write;
    let input=uncached+usage.cached_input;
    let cache=if input>0.0 {format!("{}%",(usage.cached_input/input*100.0).round() as i64)} else {"—".into()};
    let mut token=col().w_full().gap(3.0)
        .child(field_row("Cache hit",cache,t))
        .child(field_row("Uncached input",full(uncached),t))
        .child(field_row("Cached input",full(usage.cached_input),t))
        .child(field_row("Output",full(usage.output),t));
    if let Some(cost)=usage.cost {token=token.child(field_row("Cost",format!("${:.4}",cost),t));}
    let session=col().w_full().gap(3.0)
        .child(field_row("Turns",format!("{} turns · {} steps",usage.turns as u64,usage.steps as u64),t))
        .child(field_row("LLM time",usage.llm_ms.map(duration).unwrap_or_else(||"—".into()),t))
        .child(field_row("Avg time to first token",usage.ttft_ms.map(duration).unwrap_or_else(||"—".into()),t))
        .child(field_row("Tokens per second",usage.tokens_per_second.map(|n|format!("{n} tok/s")).unwrap_or_else(||"—".into()),t));
    vec![section(t,bare,"tokens",&format!("Tokens this session · {}",full(input+usage.output)),token),section(t,bare,"session","Session",session)]
}
fn duration(ms:f64)->String {if ms<1000.0 {format!("{ms}ms")} else {format!("{:.1}s",ms/1000.0)}}

fn latest_timing(s:&State,t:&Theme,width:f32,bare:bool)->El {
    // The web's Latest turn section is the full TimingView waterfall of the newest turn
    // (`ContextRing.tsx`), its axis and slowest badge included; with no turn yet it says so.
    let content=match s.source.last() {
        Some(turn)=>crate::timeline_ui::timing_view(s,turn,width,"ctx-timing",true),
        None=>col().child(text("No times reported for this chat yet.").key("usage-timing-empty").font(theme::small()).color(t.muted).wrap()),
    };
    section(t,bare,"timing","Latest turn",content)
}

pub fn body(s:&State,width:f32)->El {
    // The timing section's own card insets its rows by 12 px on each side (plus its border),
    // inside this body's 20 px and the shell's 16 px: the waterfall's columns get what is left
    // of the dialog width, or its track runs past the card's right border at phone width.
    sections(s,width-82.0,false).px(20.0).py(16.0).gap(12.0)
}

/// The same report inside the status island, which is already its frame: the sections alone, 8 px in like its rows.
pub(crate) fn inline(s:&State,width:f32)->El { sections(s,width-42.0,true).px(8.0).pt(4.0).pb(8.0).gap(8.0) }

fn sections(s:&State,timing:f32,bare:bool)->El {
    let mut body=col().key("context-details-body").w_full();
    if let Some(data)=for_current(s) {
        body=body.child(context_section(&data,s,bare));
        for section in usage_sections(&data,&s.theme,bare) {body=body.child(section);}
    }else{
        body=body.child(text("The harness has not reported a context percentage.").font(theme::small()).color(s.theme.muted).wrap());
    }
    body.child(latest_timing(s,&s.theme,timing.max(64.0),bare))
}

pub fn dialog_ui(s:&State,window:(f32,f32))->Option<El> {
    if !s.context_details_open {return None}
    let width=(window.0 - 24.0).min(560.0).max(280.0);
    Some(dialog::shell(s,"context-details","Context, usage, and timing",width,window,crate::close_context_details,body(s,width)).focus_return(if s.context_details_header { "head-context-usage" } else { "context-figure" }))
}

fn sample_value(percent:Option<f64>,compacting:bool,now:f64)->Value {
    let pct=percent.unwrap_or(61.0);
    serde_json::json!({
        "status":if compacting {"compacting"}else{"idle"},"context":{"window":200000,"tokens":200000.0*pct/100.0,"percent":percent,"categories":[
            {"id":"system","label":"System context","tokens":21000},{"id":"tools","label":"Tools","tokens":17000},{"id":"messages","label":"Messages","tokens":84000}]},
        "usage":{"turns":4,"steps":9,"input":23000,"cachedInput":36000,"cacheWrite":1000,"output":16000,"cost":0.134,"llmMs":49000,"ttftMs":820,"tokensPerSecond":32,"promptCacheExpiresAt":now+1_200_000.0},
        "contextHistory":[{"percent":26.0,"tokens":52000},{"percent":40.0,"tokens":80000},{"percent":pct,"tokens":200000.0*pct/100.0}],
    })
}

/// The same report behind another scene's chat.
pub fn sample(s:&mut State,percent:f64) {
    let value=sample_value(Some(percent),false,s.wall_now());
    if let Some(session)=&mut s.session { for key in ["context","usage","contextHistory"] { session.value[key]=value[key].clone(); } }
    s.apply_session();
}

pub fn scene(s:&mut State,percent:Option<f64>,draft:bool,compacting:bool,flight:bool) {
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"),"/../../tests/fixtures/chats/showcase.json")));
    let value=sample_value(percent,compacting,s.wall_now());
    let draft = if draft { "word ".repeat(1200) } else { String::new() };
    s.context_data=Some(ContextData::from_value(&value,&draft,s.wall_now()));
    s.context=percent.map(|p|p as f32/100.0).unwrap_or(0.0);
    s.context_details_open=flight;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn live_data_is_fixed_by_the_server_not_a_wall_clock() {
        let value=serde_json::json!({"status":"idle","context":{"window":100000,"tokens":24000,"percent":24},"usage":{"turns":1,"steps":1,"input":100,"output":20},"contextHistory":[{"percent":12,"tokens":12000},{"percent":24,"tokens":24000}]});
        let a=ContextData::from_value(&value,"draft",0.0);
        let b=ContextData::from_value(&value,"draft",9999999.0);
        assert_eq!(a.share(),Some(0.24));
        assert_eq!(a.meta(),b.meta());
        assert_eq!(a.history.len(),2);
    }
    #[test]
    fn no_reported_percentage_hides_the_ring_but_allows_a_draft_estimate() {
        let value=serde_json::json!({"context":{"window":10000,"tokens":null,"percent":null}});
        let data=ContextData::from_value(&value,&"word ".repeat(400),0.0);
        assert_eq!(data.share(),None);
        assert!(!context_tone::has_context_figure(Some(&data.context)));
        assert!(data.draft.unwrap().tokens>=500.0);
    }
    #[test]
    fn a_refresh_rests_the_button_when_its_answer_is_in() {
        let mut s=State::new();
        assert!(!receive_refresh(&mut s));
        let (tx,rx)=std::sync::mpsc::channel::<RefreshReply>();
        s.context_refresh=Some(rx);
        assert!(!receive_refresh(&mut s)&&s.context_refresh.is_some(),"still asking");
        tx.send(Err("offline".into())).unwrap();
        assert!(receive_refresh(&mut s)&&s.context_refresh.is_none());
        assert!(s.toasts.toasts.iter().any(|toast|format!("{toast:?}").contains("offline")));
    }
}
