//! Measures how long it takes to write the commands that a full screen app sends most often.
//!
//! To see the effect of a change, save a baseline before it and compare against that after it:
//!
//! ```sh
//! cargo bench --bench commands -- --save-baseline before
//! cargo bench --bench commands -- --baseline before
//! ```

use std::hint::black_box;
use std::io::{self, LineWriter, Sink, Write};
use std::sync::Mutex;

use criterion::{Criterion, criterion_group, criterion_main};
use crossterm::cursor::MoveTo;
use crossterm::style::{Attribute, Color, Colors, SetAttribute, SetColors};
use crossterm::{Command, QueueableCommand};

criterion_main!(benches);
criterion_group!(benches, commands);

fn commands(c: &mut Criterion) {
    bench_command(c, "set_colors_rgb", |i| {
        SetColors(Colors::new(gradient(i), gradient(!i)))
    });
    bench_command(c, "set_colors_named", |_| {
        SetColors(Colors::new(Color::Red, Color::Blue))
    });
    bench_command(c, "set_attribute", |_| SetAttribute(Attribute::Bold));
    bench_command(c, "move_to", |i| MoveTo(i % 200, i % 60));
}

/// Benchmarks the command returned by `command`, which is passed a different number each time.
///
/// Use the number to vary the command. Writing the same digits every time is unrealistically fast
/// because the CPU learns to predict them.
fn bench_command<C: Command>(c: &mut Criterion, name: &str, command: impl Fn(u16) -> C) {
    let mut group = c.benchmark_group(name);
    group.bench_function("stdout", |b| {
        let mut stdout = FakeStdout::default();
        let mut i = 0_u16;
        b.iter(|| {
            i = i.wrapping_add(1);
            stdout.queue(black_box(command(i))).map(drop)
        });
    });
    group.bench_function("vec", |b| {
        let mut buffer = Vec::with_capacity(64);
        let mut i = 0_u16;
        b.iter(|| {
            i = i.wrapping_add(1);
            buffer.clear();
            buffer.queue(black_box(command(i))).map(drop)
        });
    });
    group.finish();
}

fn gradient(i: u16) -> Color {
    Color::Rgb {
        r: i as u8,
        g: (i >> 3) as u8,
        b: (i >> 7) as u8,
    }
}

/// Locks and line buffers each write like [`io::Stdout`], but discards the output.
///
/// Criterion prints its results to the real one.
struct FakeStdout(Mutex<LineWriter<Sink>>);

impl Default for FakeStdout {
    fn default() -> Self {
        Self(Mutex::new(LineWriter::new(io::sink())))
    }
}

impl Write for FakeStdout {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        // `lock` rather than `get_mut`, because the cost of locking is part of the measurement.
        self.0.lock().unwrap().write(bytes)
    }

    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.0.lock().unwrap().write_all(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.lock().unwrap().flush()
    }
}
