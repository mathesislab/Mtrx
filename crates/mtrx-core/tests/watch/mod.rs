//! A time limit for each test. A test that hangs ends the run and says what
//! it did last, instead of being stopped with the whole CI job, silently.

use std::{
    cell::OnceCell,
    collections::BTreeMap,
    io::Write,
    panic::Location,
    sync::{Mutex, Once},
    time::{Duration, Instant},
};

/// All tests together take about two minutes.
const LIMIT: Duration = Duration::from_secs(300);

struct Running {
    since: Instant,
    step: String,
    step_since: Instant,
}

/// The tests that run, by name.
static RUNNING: Mutex<BTreeMap<String, Running>> = Mutex::new(BTreeMap::new());

thread_local! {
    /// This thread's test; each has a thread of its own, named after it,
    /// that ends with it.
    static TEST: OnceCell<Test> = const { OnceCell::new() };
}

struct Test(String);

impl Drop for Test {
    fn drop(&mut self) {
        RUNNING.lock().unwrap().remove(&self.0);
    }
}

/// The current test is now at `step`, at `at` in the code. Its time runs
/// from its first step.
pub fn step(step: &str, at: &Location) {
    // Not in tasks of the test, nor with one thread for all tests.
    let thread = std::thread::current();
    let Some(name) = (thread.name()).filter(|n| *n != "main" && !n.starts_with("tokio")) else {
        return;
    };
    static WATCH: Once = Once::new();
    WATCH.call_once(|| {
        std::thread::spawn(watch);
    });
    TEST.with(|test| {
        test.get_or_init(|| Test(name.to_owned()));
    });
    let now = Instant::now();
    let mut running = RUNNING.lock().unwrap();
    let test = running.entry(name.to_owned()).or_insert(Running {
        since: now,
        step: String::new(),
        step_since: now,
    });
    test.step = format!("{step} (line {})", at.line());
    test.step_since = now;
}

/// End the run once a test takes longer than [`LIMIT`].
fn watch() {
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let running = RUNNING.lock().unwrap();
        if !running.values().any(|test| test.since.elapsed() > LIMIT) {
            continue;
        }
        // Written straight to stderr: the test harness keeps back what
        // `eprintln!` prints.
        let mut out = std::io::stderr().lock();
        let _ = writeln!(out, "\nA test hangs. Those running, and their last step:");
        for (name, test) in running.iter() {
            let _ = writeln!(
                out,
                "  {name}, for {} s: {}, {} s ago",
                test.since.elapsed().as_secs(),
                test.step,
                test.step_since.elapsed().as_secs(),
            );
        }
        std::process::exit(1);
    }
}
