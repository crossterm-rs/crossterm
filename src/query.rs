//! Batched terminal capability querying.
//!
//! Sends multiple terminal queries in a single write and collects all responses
//! in one read pass, using DA1 (`ESC [ c`) as a sentinel that follows the
//! batched queries.
//!
//! Concrete query types live in their respective capability modules.

use std::{
    io,
    time::{Duration, Instant},
};

use crate::event::{
    filter::Filter,
    internal::{self, InternalEvent},
};

/// A terminal capability query that can be issued via [`QueryBatch`].
#[allow(private_interfaces)]
pub trait TerminalQuery: Clone + Send + Sync + 'static {
    type Response;
    fn query_bytes(&self) -> Vec<u8>;
    fn matches(&self, event: &InternalEvent) -> bool;
    fn extract(&self, event: Option<InternalEvent>) -> io::Result<Self::Response>;
}

/// A typed handle to retrieve one query's result from a [`QueryResults`].
///
/// Obtained by calling [`QueryBatch::add`].
pub struct QueryHandle<T> {
    idx: usize,
    extract: Box<dyn Fn(Option<InternalEvent>) -> io::Result<T>>,
}

/// Results returned by [`QueryBatch::execute`].
pub struct QueryResults {
    results: Vec<Option<InternalEvent>>,
}

impl QueryResults {
    /// Extracts the response for the given handle.
    pub fn get<T>(&self, handle: &QueryHandle<T>) -> io::Result<T> {
        (handle.extract)(self.results[handle.idx].clone())
    }
}

type Matcher = Box<dyn Fn(&InternalEvent) -> bool + Send + Sync>;

struct BatchFilter {
    matchers: Vec<Matcher>,
}

impl Filter for BatchFilter {
    fn eval(&self, event: &InternalEvent) -> bool {
        // Always pass DA1; it ends the batch read loop.
        matches!(event, InternalEvent::PrimaryDeviceAttributes(_))
            || self.matchers.iter().any(|m| m(event))
    }
}

/// Sends multiple terminal queries in one write and collects all responses.
///
/// All queries are written together followed by a DA1 sentinel (`ESC [ c`).
/// Reads until the DA1 reply arrives or the timeout expires; any queries that
/// haven't responded by then are returned as `None`.
///
/// Concrete query types are defined in capability modules (e.g. `colors`,
/// `graphics`).
///
/// # Example
///
/// ```no_run
/// # #[cfg(unix)] {
/// use crossterm::query::QueryBatch;
///
/// let mut batch = QueryBatch::new();
/// // batch.add(SomeQuery) for each capability query you want to issue
/// let _results = batch.execute()?;
/// # }
/// # Ok::<(), std::io::Error>(())
/// ```
pub struct QueryBatch {
    /// How long [`execute`](Self::execute) waits for the DA1 reply before giving up.
    pub timeout: Duration,
    bytes: Vec<Vec<u8>>,
    matchers: Vec<Matcher>,
}

impl Default for QueryBatch {
    fn default() -> Self {
        Self::new()
    }
}

impl QueryBatch {
    pub fn new() -> Self {
        Self {
            timeout: Duration::from_secs(2),
            bytes: Vec::new(),
            matchers: Vec::new(),
        }
    }

    /// Builder-style setter for the [`timeout`](field@Self::timeout) field.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Registers a query and returns a handle for retrieving its result.
    pub fn add<Q: TerminalQuery>(&mut self, query: Q) -> QueryHandle<Q::Response> {
        let idx = self.bytes.len();
        let q = query.clone();
        self.bytes.push(query.query_bytes());
        self.matchers.push(Box::new(move |e| q.matches(e)));
        QueryHandle {
            idx,
            extract: Box::new(move |e| query.extract(e)),
        }
    }

    /// Sends all queries plus a DA1 sentinel and reads until the DA1 reply arrives.
    pub fn execute(self) -> io::Result<QueryResults> {
        let filter = BatchFilter {
            matchers: self.matchers,
        };

        let _queries = internal::lock_queries();
        internal::drain_stale_replies()?;

        let mut bytes: Vec<u8> = self.bytes.into_iter().flatten().collect();
        bytes.extend_from_slice(b"\x1B[c"); // DA1 sentinel
        crate::event::write_query(&bytes)?;

        let mut replies = Replies::new(filter.matchers.len());
        let deadline = Instant::now() + self.timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if !internal::poll(Some(remaining), &filter)? {
                break;
            }
            if replies.take(&filter.matchers, internal::read(&filter)?) {
                break;
            }
        }

        Ok(QueryResults {
            results: replies.results,
        })
    }
}

/// Matches a batch's replies to its queries. Replies carry no request id, so this relies on
/// terminals answering in the order they were asked.
struct Replies {
    results: Vec<Option<InternalEvent>>,
}

impl Replies {
    fn new(queries: usize) -> Self {
        Self {
            results: vec![None; queries],
        }
    }

    /// Gives `event` to the earliest unanswered query whose matcher accepts it, and returns
    /// whether it is the DA1 sentinel that ends the batch. The sentinel is the last reply, so it
    /// answers every query still waiting for DA1.
    fn take(&mut self, matchers: &[Matcher], event: InternalEvent) -> bool {
        let is_da1 = matches!(event, InternalEvent::PrimaryDeviceAttributes(_));
        for (matcher, result) in matchers.iter().zip(&mut self.results) {
            if result.is_none() && matcher(&event) {
                *result = Some(event.clone());
                if !is_da1 {
                    break;
                }
            }
        }
        is_da1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cpr(column: u16) -> InternalEvent {
        InternalEvent::CursorPosition(column, 0)
    }

    fn da1() -> InternalEvent {
        InternalEvent::PrimaryDeviceAttributes(vec![62])
    }

    fn cpr_query() -> Matcher {
        Box::new(|e| matches!(e, InternalEvent::CursorPosition(..)))
    }

    fn da1_query() -> Matcher {
        Box::new(|e| matches!(e, InternalEvent::PrimaryDeviceAttributes(_)))
    }

    #[test]
    fn replies_go_to_the_earliest_waiting_query() {
        #[rustfmt::skip]
        let cases: Vec<(&str, Vec<Matcher>, Vec<InternalEvent>, Vec<Option<InternalEvent>>)> = vec![
            ("repeated queries in order", vec![cpr_query(), cpr_query()], vec![cpr(1), cpr(2), da1()], vec![Some(cpr(1)), Some(cpr(2))]),
            ("surplus reply dropped", vec![cpr_query()], vec![cpr(1), cpr(2), da1()], vec![Some(cpr(1))]),
            ("sentinel answers all DA1 queries", vec![cpr_query(), da1_query(), da1_query()], vec![da1()], vec![None, Some(da1()), Some(da1())]),
        ];
        for (name, matchers, events, expected) in cases {
            let mut replies = Replies::new(matchers.len());
            for event in events {
                replies.take(&matchers, event);
            }
            assert_eq!(replies.results, expected, "{name}");
        }
    }
}
