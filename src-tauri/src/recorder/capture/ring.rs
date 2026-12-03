use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

struct Inner<T> {
  slots: Box<[UnsafeCell<T>]>,
  head: AtomicUsize,
  tail: AtomicUsize,
}

unsafe impl<T: Send> Sync for Inner<T> {}

pub struct Producer<T> {
  inner: Arc<Inner<T>>,
}

pub struct Consumer<T> {
  inner: Arc<Inner<T>>,
}

pub fn spsc<T: Copy + Default>(capacity: usize) -> (Producer<T>, Consumer<T>) {
  let slots = (0..capacity.max(1)).map(|_| UnsafeCell::new(T::default())).collect();
  let inner = Arc::new(Inner {
    slots,
    head: AtomicUsize::new(0),
    tail: AtomicUsize::new(0),
  });
  (Producer { inner: inner.clone() }, Consumer { inner })
}

impl<T: Copy> Producer<T> {
  pub fn free(&self) -> usize {
    let head = self.inner.head.load(Ordering::Relaxed);
    let tail = self.inner.tail.load(Ordering::Acquire);
    self.inner.slots.len() - head.wrapping_sub(tail)
  }

  pub fn push_all(&mut self, items: &[T]) -> bool {
    if items.len() > self.free() {
      return false;
    }
    let cap = self.inner.slots.len();
    let head = self.inner.head.load(Ordering::Relaxed);
    for (i, item) in items.iter().enumerate() {
      let idx = head.wrapping_add(i) % cap;
      unsafe { *self.inner.slots[idx].get() = *item };
    }
    self.inner.head.store(head.wrapping_add(items.len()), Ordering::Release);
    true
  }
}

impl<T: Copy> Consumer<T> {
  pub fn len(&self) -> usize {
    let tail = self.inner.tail.load(Ordering::Relaxed);
    let head = self.inner.head.load(Ordering::Acquire);
    head.wrapping_sub(tail)
  }

  pub fn pop_into(&mut self, out: &mut [T]) -> usize {
    let n = out.len().min(self.len());
    let cap = self.inner.slots.len();
    let tail = self.inner.tail.load(Ordering::Relaxed);
    for (i, slot) in out.iter_mut().take(n).enumerate() {
      let idx = tail.wrapping_add(i) % cap;
      *slot = unsafe { *self.inner.slots[idx].get() };
    }
    self.inner.tail.store(tail.wrapping_add(n), Ordering::Release);
    n
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn push_pop_preserves_order_across_wraparound() {
    let (mut tx, mut rx) = spsc::<u32>(8);
    let mut next = 0u32;
    let mut expect = 0u32;
    for _ in 0..50 {
      let batch: Vec<u32> = (0..5).map(|i| next + i).collect();
      assert!(tx.push_all(&batch));
      next += 5;
      let mut out = [0u32; 5];
      assert_eq!(rx.pop_into(&mut out), 5);
      for v in out {
        assert_eq!(v, expect);
        expect += 1;
      }
    }
  }

  #[test]
  fn push_all_is_all_or_nothing_when_full() {
    let (mut tx, mut rx) = spsc::<u8>(4);
    assert!(tx.push_all(&[1, 2, 3]));
    assert!(!tx.push_all(&[4, 5]));
    assert_eq!(tx.free(), 1);
    let mut out = [0u8; 8];
    assert_eq!(rx.pop_into(&mut out), 3);
    assert_eq!(&out[..3], &[1, 2, 3]);
    assert!(tx.push_all(&[4, 5, 6, 7]));
  }

  #[test]
  fn cross_thread_stream_is_lossless_and_ordered() {
    let (mut tx, mut rx) = spsc::<u32>(64);
    let total = 100_000u32;
    let producer = std::thread::spawn(move || {
      let mut i = 0u32;
      while i < total {
        if tx.push_all(&[i]) {
          i += 1;
        } else {
          std::thread::yield_now();
        }
      }
    });
    let mut expect = 0u32;
    let mut buf = [0u32; 16];
    while expect < total {
      let n = rx.pop_into(&mut buf);
      for v in &buf[..n] {
        assert_eq!(*v, expect);
        expect += 1;
      }
      if n == 0 {
        std::thread::yield_now();
      }
    }
    producer.join().unwrap();
  }
}
