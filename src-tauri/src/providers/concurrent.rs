//! Waiting on several requests at once. Lyric lookups spend nearly all their time waiting on
//! servers, so one thread can keep many of them in flight.

use std::future::{poll_fn, Future};
use std::pin::Pin;
use std::task::Poll;

pub type Task<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Waits for whichever task finishes first, removes it and returns its key and output.
/// Never returns if `tasks` is empty.
pub async fn next_finished<K, T>(tasks: &mut Vec<(K, Task<'_, T>)>) -> (K, T) {
    poll_fn(|cx| {
        for i in 0..tasks.len() {
            if let Poll::Ready(output) = tasks[i].1.as_mut().poll(cx) {
                let (key, _) = tasks.remove(i);
                return Poll::Ready((key, output));
            }
        }
        Poll::Pending
    })
    .await
}

/// Runs every task at once and returns the outputs in the order the tasks were given.
pub async fn join_in_order<T>(tasks: Vec<Task<'_, T>>) -> Vec<T> {
    let mut outputs: Vec<Option<T>> = tasks.iter().map(|_| None).collect();
    let mut running: Vec<(usize, Task<'_, T>)> = tasks.into_iter().enumerate().collect();
    while !running.is_empty() {
        let (index, output) = next_finished(&mut running).await;
        outputs[index] = Some(output);
    }
    outputs.into_iter().flatten().collect()
}
