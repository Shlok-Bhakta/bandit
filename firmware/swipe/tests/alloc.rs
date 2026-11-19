//! `decode` never touches the heap: counted with a wrapping global allocator, per thread so the
//! test harness's own allocations do not count.

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use swipe::{Decoder, LEXICON};

struct Counting;

thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATIONS.try_with(|c| c.set(c.get() + 1));
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) { unsafe { System.dealloc(ptr, layout) } }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let _ = ALLOCATIONS.try_with(|c| c.set(c.get() + 1));
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

#[test]
fn decode_does_not_allocate() {
    let decoder = Decoder::new(LEXICON);
    let mut rng = common::Rng::new(3);
    let traces: Vec<_> = ["the", "information", "rebase", "we", "a"].iter().map(|w| common::synth(w, &mut rng, &common::LEVELS[1])).collect();
    let tap = vec![[1.0f32, 2.0]; 30];
    let located = Decoder::on_screen(LEXICON);
    let on_screen: Vec<_> = ["people", "we"].iter().map(|w| common::synth_on_screen(w, &mut rng, &common::SCREEN_LEVELS[1])).collect();
    let mut out = [None; 8];
    let before = ALLOCATIONS.with(Cell::get);
    let mut found = 0;
    for t in traces.iter().chain([&tap]) {
        found += decoder.decode(t, &mut out);
    }
    for t in &on_screen {
        found += located.decode(t, &mut out);
    }
    assert_eq!(ALLOCATIONS.with(Cell::get) - before, 0, "decode allocated");
    assert!(found > 0);
}
