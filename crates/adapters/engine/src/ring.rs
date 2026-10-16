//! Lock-free single-producer single-consumer queues (thin wrappers around `rtrb`).

use rtrb::{Consumer, Producer, RingBuffer};

/// Producing side of a sample ring.
pub(crate) type FrameProducer = Producer<f32>;
/// Consuming side of a sample ring.
pub(crate) type FrameConsumer = Consumer<f32>;

/// A ring of `capacity` samples.
pub(crate) fn frame_ring(capacity: usize) -> (FrameProducer, FrameConsumer) {
    RingBuffer::new(capacity)
}

/// A queue of `capacity` messages.
pub(crate) fn queue<T>(capacity: usize) -> (Producer<T>, Consumer<T>) {
    RingBuffer::new(capacity)
}

/// Copies `n` readable samples into `out` and consumes them; returns how many were copied.
pub(crate) fn read_into(consumer: &mut FrameConsumer, out: &mut [f32]) -> usize {
    let n = out.len().min(consumer.slots());
    if n == 0 {
        return 0;
    }
    match consumer.read_chunk(n) {
        Ok(chunk) => {
            let (first, second) = chunk.as_slices();
            out[..first.len()].copy_from_slice(first);
            out[first.len()..first.len() + second.len()].copy_from_slice(second);
            chunk.commit_all();
            n
        }
        Err(_) => 0,
    }
}

/// Discards up to `n` readable samples; returns how many were discarded.
pub(crate) fn discard(consumer: &mut FrameConsumer, n: usize) -> usize {
    let n = n.min(consumer.slots());
    if n == 0 {
        return 0;
    }
    match consumer.read_chunk(n) {
        Ok(chunk) => {
            chunk.commit_all();
            n
        }
        Err(_) => 0,
    }
}
