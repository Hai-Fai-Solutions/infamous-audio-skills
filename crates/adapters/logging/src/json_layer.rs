//! A `tracing` layer that writes one JSON object per event (spec section 3.2).
//!
//! `trace_id` and `span_id` are generated here so file logs correlate without OpenTelemetry.
//! When OTLP export is enabled, exported logs carry OpenTelemetry's own ids.

use std::fmt;
use std::io::Write;

use serde_json::{Map, Value};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::Context;
use tracing_subscriber::registry::LookupSpan;

/// Version of the log line schema; bump when field names or meanings change.
pub const SCHEMA_VERSION: u64 = 1;

#[derive(Default)]
struct JsonVisitor(Map<String, Value>);

impl Visit for JsonVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.0
            .insert(field.name().to_owned(), Value::String(format!("{value:?}")));
    }
    fn record_str(&mut self, field: &Field, value: &str) {
        self.0
            .insert(field.name().to_owned(), Value::String(value.to_owned()));
    }
    fn record_i64(&mut self, field: &Field, value: i64) {
        self.0.insert(field.name().to_owned(), Value::from(value));
    }
    fn record_u64(&mut self, field: &Field, value: u64) {
        self.0.insert(field.name().to_owned(), Value::from(value));
    }
    fn record_f64(&mut self, field: &Field, value: f64) {
        self.0.insert(field.name().to_owned(), Value::from(value));
    }
    fn record_bool(&mut self, field: &Field, value: bool) {
        self.0.insert(field.name().to_owned(), Value::Bool(value));
    }
}

/// Fields recorded on a span, plus its correlation ids.
struct SpanData {
    fields: Map<String, Value>,
    trace_id: String,
    span_id: String,
}

/// Writes JSON Lines to `make_writer`.
pub struct JsonLinesLayer<W> {
    make_writer: W,
    static_fields: Map<String, Value>,
}

impl<W> JsonLinesLayer<W> {
    /// Layer adding `static_fields` (service and session fields) to every line.
    pub fn new(make_writer: W, static_fields: Map<String, Value>) -> Self {
        Self {
            make_writer,
            static_fields,
        }
    }
}

fn level_name(level: &Level) -> &'static str {
    match *level {
        Level::TRACE => "trace",
        Level::DEBUG => "debug",
        Level::INFO => "info",
        Level::WARN => "warn",
        Level::ERROR => "error",
    }
}

fn new_span_id() -> String {
    format!("{:016x}", uuid::Uuid::new_v4().as_u64_pair().0)
}

impl<S, W> Layer<S> for JsonLinesLayer<W>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    W: for<'w> MakeWriter<'w> + 'static,
{
    fn on_new_span(&self, attrs: &Attributes<'_>, id: &Id, ctx: Context<'_, S>) {
        let Some(span) = ctx.span(id) else { return };
        let mut visitor = JsonVisitor::default();
        attrs.record(&mut visitor);
        let trace_id = span
            .parent()
            .and_then(|parent| {
                parent
                    .extensions()
                    .get::<SpanData>()
                    .map(|d| d.trace_id.clone())
            })
            .unwrap_or_else(|| format!("{:032x}", uuid::Uuid::new_v4().as_u128()));
        span.extensions_mut().insert(SpanData {
            fields: visitor.0,
            trace_id,
            span_id: new_span_id(),
        });
    }

    fn on_record(&self, id: &Id, values: &Record<'_>, ctx: Context<'_, S>) {
        let Some(span) = ctx.span(id) else { return };
        let mut visitor = JsonVisitor::default();
        values.record(&mut visitor);
        if let Some(data) = span.extensions_mut().get_mut::<SpanData>() {
            data.fields.extend(visitor.0);
        }
    }

    fn on_event(&self, event: &Event<'_>, ctx: Context<'_, S>) {
        let mut line = self.static_fields.clone();
        if let Some(scope) = ctx.event_scope(event) {
            for span in scope.from_root() {
                if let Some(data) = span.extensions().get::<SpanData>() {
                    line.extend(data.fields.clone());
                    line.insert("trace_id".into(), Value::String(data.trace_id.clone()));
                    line.insert("span_id".into(), Value::String(data.span_id.clone()));
                }
            }
        }
        let mut visitor = JsonVisitor::default();
        event.record(&mut visitor);
        line.extend(visitor.0);
        // Core keys go last so no span or event field can overwrite them.
        let timestamp = OffsetDateTime::now_utc()
            .format(&Rfc3339)
            .unwrap_or_default();
        line.insert("timestamp".into(), Value::String(timestamp));
        line.insert(
            "level".into(),
            Value::String(level_name(event.metadata().level()).into()),
        );
        line.insert(
            "target".into(),
            Value::String(event.metadata().target().into()),
        );
        if let Ok(mut text) = serde_json::to_string(&line) {
            text.push('\n');
            // Logging cannot report its own write failures; a failed line is dropped.
            let _ = self.make_writer.make_writer().write_all(text.as_bytes());
        }
    }
}
