//! Nothing is allocated per frame: the gate runs on the thread that
//! delivers sound, where waiting for the allocator is a gap in the voice.
//! Counted with an allocator that counts, on this thread only.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use schatter_gate::corpus::{bus, mix, sentence};
use schatter_gate::{FRAME, Gate, Mode, Settings};

struct Counting;

thread_local! {
    static COUNT: Cell<u64> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = COUNT.try_with(|c| c.set(c.get() + 1));
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let _ = COUNT.try_with(|c| c.set(c.get() + 1));
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn count() -> u64 {
    COUNT.with(|c| c.get())
}

#[test]
fn nothing_is_allocated_per_frame() {
    let s = sentence(-30.0, 1.0, 1.0, 1).samples;
    let input = mix(&bus(s.len() as f64 / 48_000.0, -25.0, 1), &s, 0.0);
    let counted = count();
    let mut gate = Gate::new(Settings::default());
    assert!(count() > counted, "the counting does not count");
    // The first frame may: RNNoise's FFT keeps its plans per thread.
    gate.process(&input[..FRAME]);
    let before = count();
    for (n, f) in input.as_chunks::<FRAME>().0.iter().enumerate() {
        if n % 50 == 0 {
            gate.set(Settings {
                mode: if n % 100 == 0 {
                    Mode::Always
                } else {
                    Mode::Voice
                },
                ..Settings::default()
            });
        }
        std::hint::black_box(gate.process(f));
        std::hint::black_box(gate.process(&f[..10]));
    }
    let made = count() - before;
    assert_eq!(made, 0, "{made} allocations while processing");
}
