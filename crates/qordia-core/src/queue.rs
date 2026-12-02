//! A FIFO queue with a capacity fixed at construction (Power of 10, rules 2 and 3).

use core::fmt;
use std::collections::VecDeque;

use crate::error::CoreError;
use crate::limits::Limit;

/// A first-in, first-out queue that never grows past its capacity. Storage is allocated
/// once, in [`BoundedQueue::new`]; a push onto a full queue hands the item back.
pub struct BoundedQueue<T> {
    items: VecDeque<T>,
    capacity: usize,
}

impl<T> BoundedQueue<T> {
    /// Creates an empty queue holding at most `capacity` items.
    ///
    /// # Errors
    ///
    /// [`CoreError::ZeroCapacity`] for a capacity of 0, and [`CoreError::LimitExceeded`]
    /// when `capacity` is above [`Limit::QueueDepth`].
    pub fn new(capacity: usize) -> Result<Self, CoreError> {
        if capacity == 0 {
            return Err(CoreError::ZeroCapacity);
        }
        Limit::QueueDepth.check(capacity)?;
        Ok(Self {
            items: VecDeque::with_capacity(capacity),
            capacity,
        })
    }

    /// Appends `item` at the back.
    ///
    /// # Errors
    ///
    /// [`Overflow`] carrying `item` back when the queue is full.
    pub fn try_push(&mut self, item: T) -> Result<(), Overflow<T>> {
        if self.is_full() {
            return Err(Overflow {
                item,
                capacity: self.capacity,
            });
        }
        self.items.push_back(item);
        debug_assert!(self.items.len() <= self.capacity);
        Ok(())
    }

    /// Removes and returns the front item.
    pub fn pop(&mut self) -> Option<T> {
        self.items.pop_front()
    }

    /// The front item, without removing it.
    #[must_use]
    pub fn peek(&self) -> Option<&T> {
        self.items.front()
    }

    /// Number of queued items.
    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether the queue holds no items.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Whether the next push would overflow.
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.items.len() >= self.capacity
    }

    /// The fixed capacity.
    #[must_use]
    pub const fn capacity(&self) -> usize {
        self.capacity
    }
}

impl<T> fmt::Debug for BoundedQueue<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BoundedQueue")
            .field("len", &self.items.len())
            .field("capacity", &self.capacity)
            .finish_non_exhaustive()
    }
}

/// A rejected push. It owns the item so nothing is silently dropped.
pub struct Overflow<T> {
    item: T,
    capacity: usize,
}

impl<T> Overflow<T> {
    /// Takes the rejected item back.
    #[must_use]
    pub fn into_inner(self) -> T {
        self.item
    }

    /// The typed error to propagate.
    #[must_use]
    pub const fn error(&self) -> CoreError {
        CoreError::QueueFull {
            capacity: self.capacity,
        }
    }
}

impl<T> fmt::Debug for Overflow<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Overflow")
            .field("capacity", &self.capacity)
            .finish_non_exhaustive()
    }
}

impl<T> fmt::Display for Overflow<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.error(), f)
    }
}

impl<T> std::error::Error for Overflow<T> {}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn capacity_must_be_between_one_and_the_queue_depth_limit() {
        assert!(matches!(
            BoundedQueue::<u8>::new(0),
            Err(CoreError::ZeroCapacity)
        ));
        let max = Limit::QueueDepth.max();
        assert_eq!(
            BoundedQueue::<u8>::new(max).map(|q| q.capacity()).ok(),
            Some(max)
        );
        assert!(matches!(
            BoundedQueue::<u8>::new(max + 1),
            Err(CoreError::LimitExceeded {
                limit: Limit::QueueDepth,
                ..
            })
        ));
    }

    #[test]
    fn full_queue_hands_the_item_back() {
        let mut q = BoundedQueue::new(2).unwrap();
        q.try_push("a").unwrap();
        q.try_push("b").unwrap();
        assert!(q.is_full());
        let overflow = q.try_push("c").unwrap_err();
        assert_eq!(overflow.error(), CoreError::QueueFull { capacity: 2 });
        assert_eq!(overflow.to_string(), "queue is full (capacity 2)");
        assert_eq!(format!("{overflow:?}"), "Overflow { capacity: 2, .. }");
        assert_eq!(overflow.into_inner(), "c");
        assert_eq!(q.peek(), Some(&"a"));
        assert_eq!(format!("{q:?}"), "BoundedQueue { len: 2, capacity: 2, .. }");
    }

    #[derive(Clone, Debug)]
    enum Op {
        Push(u16),
        Pop,
    }

    fn op() -> impl Strategy<Value = Op> {
        prop_oneof![any::<u16>().prop_map(Op::Push), Just(Op::Pop)]
    }

    proptest! {
        /// Model-based: the queue behaves like an unbounded FIFO that refuses pushes at capacity.
        #[test]
        fn behaves_like_a_capped_fifo(capacity in 1usize..=32, ops in proptest::collection::vec(op(), 0..200)) {
            let mut q = BoundedQueue::new(capacity).unwrap();
            let mut model = VecDeque::new();
            for op in ops {
                match op {
                    Op::Push(v) => {
                        let accepted = q.try_push(v).is_ok();
                        prop_assert_eq!(accepted, model.len() < capacity);
                        if accepted { model.push_back(v); }
                    }
                    Op::Pop => prop_assert_eq!(q.pop(), model.pop_front()),
                }
                prop_assert!(q.len() <= q.capacity());
                prop_assert_eq!(q.len(), model.len());
                prop_assert_eq!(q.is_empty(), model.is_empty());
            }
        }
    }
}
