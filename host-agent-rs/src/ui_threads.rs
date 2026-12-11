use std::sync::{Mutex, atomic::{AtomicBool,Ordering}};
use std::thread::{self,JoinHandle};

static THREADS: Mutex<Vec<JoinHandle<()>>> = Mutex::new(Vec::new());
static CLOSING: AtomicBool = AtomicBool::new(false);

pub fn spawn(f: impl FnOnce() + Send + 'static) {
    let mut threads=THREADS.lock().unwrap_or_else(|e| e.into_inner());
    if closing() { return }
    threads.retain(|t| !t.is_finished());
    threads.push(thread::spawn(f));
}
pub fn closing() -> bool { CLOSING.load(Ordering::Acquire) }
pub fn begin_shutdown() { CLOSING.store(true,Ordering::Release); }
pub fn join() {
    let threads=std::mem::take(&mut *THREADS.lock().unwrap_or_else(|e| e.into_inner()));
    for t in threads { let _ = t.join(); }
}
