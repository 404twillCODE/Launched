//! A tiny scoped worker pool: a few threads pull items from a shared queue.

use std::sync::Mutex;

/// Runs `f` over `items` on up to `workers` threads and returns the results in input order.
/// With `background`, each worker lowers its own CPU and disk priority first.
pub fn run<T, R, F>(items: Vec<T>, workers: usize, background: bool, f: F) -> Vec<R>
where
    T: Send,
    R: Send,
    F: Fn(T) -> R + Sync,
{
    let n = items.len();
    if n == 0 {
        return Vec::new();
    }
    let queue = Mutex::new(
        items
            .into_iter()
            .enumerate()
            .collect::<std::collections::VecDeque<_>>(),
    );
    let results: Mutex<Vec<Option<R>>> = Mutex::new((0..n).map(|_| None).collect());
    std::thread::scope(|s| {
        for _ in 0..workers.clamp(1, n) {
            s.spawn(|| {
                if background {
                    crate::sys::enter_background_mode();
                }
                loop {
                    let next = queue.lock().unwrap().pop_front();
                    let Some((i, item)) = next else { break };
                    let r = f(item);
                    results.lock().unwrap()[i] = Some(r);
                }
            });
        }
    });
    results
        .into_inner()
        .unwrap()
        .into_iter()
        .flatten()
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn keeps_order() {
        let out = super::run((0..50).collect(), 4, true, |x: i32| x * 2);
        assert_eq!(out, (0..50).map(|x| x * 2).collect::<Vec<_>>());
        assert!(super::run(Vec::<i32>::new(), 4, false, |x| x).is_empty());
    }
}
