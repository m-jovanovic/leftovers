//! Runs plans that cannot affect one another at the same time.
//!
//! No check is left out or older for it: each plan still looks at everything
//! once its turn has begun. Those that ask at the same time share one look.

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError, mpsc},
    thread,
};

use super::{Action, Plan, Target};

/// Most of their time goes into waiting for something to stop. Docker stops
/// more than this at once when it is given several.
const MOST: usize = 16;

/// Deleting a worktree keeps a core and the disk busy, so with more of them
/// each would only take longer between its last look and its command.
fn most_worktrees() -> usize {
    thread::available_parallelism().map_or(1, |cores| cores.get()).min(4)
}

/// What happens to one plan in `run_all`.
#[derive(Debug)]
pub enum Event {
    Started,
    /// How many of its steps are finished.
    Done(usize),
    Ended(Result<(), String>),
}

/// Calls `run` with the place of each plan in `plans`, on threads of its own,
/// and returns when all have ended. Plans of one kind start before those of
/// the next, and those only once the ones before have ended. `tell` hears what
/// happens, always on the thread that called this.
pub fn run_all(
    plans: &[Plan],
    run: impl Fn(usize, &mut dyn FnMut(usize)) -> Result<(), String> + Sync,
    mut tell: impl FnMut(usize, Event),
) {
    let run = &run;
    let most_worktrees = most_worktrees();
    let reach: Vec<Reach> = plans.iter().map(Reach::of).collect();
    let mut waiting: Vec<usize> = (0..plans.len()).collect();
    let mut running: Vec<usize> = Vec::new();
    let (sender, events) = mpsc::channel();
    thread::scope(|scope| {
        loop {
            while let Some(at) = next(&reach, &waiting, &running) {
                let most = match reach[waiting[at]].target {
                    Target::Worktree(_) => most_worktrees,
                    _ => MOST,
                };
                if running.len() >= most {
                    break;
                }
                let index = waiting.remove(at);
                running.push(index);
                tell(index, Event::Started);
                let sender = sender.clone();
                scope.spawn(move || {
                    let send = |event| {
                        let _ = sender.send((index, event));
                    };
                    let mut done = |steps| send(Event::Done(steps));
                    // The others wait for its end, however it comes.
                    let result = catch_unwind(AssertUnwindSafe(|| run(index, &mut done)));
                    let result = result.unwrap_or_else(|_| Err("Something went wrong".into()));
                    send(Event::Ended(result));
                });
            }
            if running.is_empty() {
                return;
            }
            let Ok((index, event)) = events.recv() else { return };
            if matches!(event, Event::Ended(_)) {
                running.retain(|other| *other != index);
            }
            tell(index, event);
        }
    });
}

/// The place in `waiting` of a plan that can start now. Never one of another
/// kind than the first: what runs in a worktree has to go before it.
fn next(reach: &[Reach], waiting: &[usize], running: &[usize]) -> Option<usize> {
    let first = &reach[*waiting.first()?];
    waiting
        .iter()
        .take_while(|index| reach[**index].is_like(first))
        .position(|index| running.iter().all(|other| !reach[*index].clashes(&reach[*other])))
}

/// What a plan can have an effect on.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Reach {
    target: Target,
    /// The repository it changes.
    project: Option<PathBuf>,
}

impl Reach {
    fn of(plan: &Plan) -> Self {
        let project = plan.actions.iter().find_map(|action| match action {
            Action::RemoveWorktree { project, .. } => Some(project.clone()),
            _ => None,
        });
        Self { target: plan.target.clone(), project }
    }

    fn is_like(&self, other: &Self) -> bool {
        std::mem::discriminant(&self.target) == std::mem::discriminant(&other.target)
    }

    /// Whether one could change what the other goes by. In one repository, a
    /// branch that is deleted may be what still has the commits of another
    /// worktree, and git can only change some of its files one at a time.
    fn clashes(&self, other: &Self) -> bool {
        match (&self.target, &other.target) {
            (Target::Worktree(_), Target::Worktree(_)) => {
                self.project.is_none() || other.project.is_none() || self.project == other.project
            }
            (one, two) => !self.is_like(other) || one == two,
        }
    }
}

/// The plans that run right now, whoever runs them.
static RUNNING: Mutex<Vec<Reach>> = Mutex::new(Vec::new());
static ONE_ENDED: Condvar = Condvar::new();

/// A plan may run while this is there.
#[derive(Debug)]
pub(super) struct Turn(Reach);

impl Turn {
    /// Waits for every plan that this one could clash with, and then sees what
    /// they left.
    pub fn wait_for(plan: &Plan) -> Self {
        let reach = Reach::of(plan);
        let clashes = |running: &mut Vec<Reach>| running.iter().any(|it| reach.clashes(it));
        let running = ONE_ENDED.wait_while(lock(&RUNNING), clashes);
        running.unwrap_or_else(PoisonError::into_inner).push(reach.clone());
        Self(reach)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        // Equal ones clash, so there is only this one.
        lock(&RUNNING).retain(|reach| *reach != self.0);
        ONE_ENDED.notify_all();
    }
}

/// This many looks may run at once. Whoever asks beyond that waits and shares
/// the next one, so that a crowd does not start as many programs. Only a crowd
/// does: a look can take long when Docker does not answer.
pub(super) const MOST_LOOKS: usize = 4;

/// One look for all who wait for one. It starts after the last of them asked,
/// so nobody gets to see how things were before that.
#[derive(Debug)]
pub(super) struct Shared<Q, T> {
    most: usize,
    state: Mutex<State<Q, T>>,
    changed: Condvar,
}

#[derive(Debug)]
struct State<Q, T> {
    looking: usize,
    /// Those who wait for a look that has not started.
    next: Option<Arc<Group<Q, T>>>,
}

#[derive(Debug)]
struct Group<Q, T> {
    questions: Mutex<Vec<Q>>,
    /// Empty if the look panicked.
    found: OnceLock<Option<Arc<T>>>,
}

impl<Q: Clone, T> Shared<Q, T> {
    pub const fn new(most: usize) -> Self {
        let state = State { looking: 0, next: None };
        Self { most, state: Mutex::new(state), changed: Condvar::new() }
    }

    /// `look` gets the questions of everyone it is for.
    pub fn look(&self, questions: &[Q], look: impl Fn(&[Q]) -> T) -> Arc<T> {
        loop {
            let mut state = lock(&self.state);
            let new = || Group { questions: Mutex::default(), found: OnceLock::new() };
            let group = state.next.get_or_insert_with(|| Arc::new(new())).clone();
            lock(&group.questions).extend_from_slice(questions);

            let waits = |state: &mut State<Q, T>| {
                let is_next = state.next.as_ref().is_some_and(|next| Arc::ptr_eq(next, &group));
                group.found.get().is_none() && !(is_next && state.looking < self.most)
            };
            state = self.changed.wait_while(state, waits).unwrap_or_else(PoisonError::into_inner);
            match group.found.get() {
                Some(Some(found)) => return found.clone(),
                Some(None) => continue,
                None => {}
            }
            // From here on nobody can join.
            state.next = None;
            state.looking += 1;
            drop(state);
            let _looking = Looking { shared: self, group: &group };
            let found = Arc::new(look(&lock(&group.questions)));
            let _ = group.found.set(Some(found.clone()));
            return found;
        }
    }
}

/// Lets the others go on when a look ends, also when it panics.
struct Looking<'a, Q, T> {
    shared: &'a Shared<Q, T>,
    group: &'a Group<Q, T>,
}

impl<Q, T> Drop for Looking<'_, Q, T> {
    fn drop(&mut self) {
        let _ = self.group.found.set(None);
        lock(&self.shared.state).looking -= 1;
        self.shared.changed.notify_all();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
impl<Q, T> Shared<Q, T> {
    /// Waits until there are this many looks and questions for the next one.
    pub fn await_asking(&self, count: usize) {
        let asking = || {
            let state = lock(&self.state);
            state.looking + state.next.as_ref().map_or(0, |next| lock(&next.questions).len())
        };
        while asking() < count {
            thread::yield_now();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{super::tests::worktree, *};

    fn plan(target: Target) -> Plan {
        Plan::example(target, String::new(), Vec::new(), None)
    }

    fn container(name: usize) -> Plan {
        plan(Target::Container(name.to_string()))
    }

    fn run_all_quietly(plans: &[Plan], run: impl Fn(usize) + Sync) {
        let run = |index: usize, _: &mut dyn FnMut(usize)| {
            run(index);
            Ok(())
        };
        run_all(plans, run, |_, _| ());
    }

    /// What ran at the same time as each plan, itself included, at most.
    fn crowds(plans: &[Plan]) -> Vec<Vec<usize>> {
        let running = Mutex::new(Vec::new());
        let crowds = Mutex::new(vec![Vec::new(); plans.len()]);
        run_all_quietly(plans, |index| {
            lock(&running).push(index);
            let started = Instant::now();
            while started.elapsed() < Duration::from_millis(300) {
                let now = lock(&running).clone();
                let crowd = &mut lock(&crowds)[index];
                crowd.extend(now);
                crowd.sort_unstable();
                crowd.dedup();
                thread::sleep(Duration::from_millis(5));
            }
            lock(&running).retain(|other| *other != index);
        });
        crowds.into_inner().unwrap()
    }

    #[test]
    fn only_what_cannot_clash_runs_at_the_same_time() {
        let plans = [
            plan(Target::Process { pid: 7, started_at: None }),
            plan(Target::Process { pid: 8, started_at: None }),
            container(1),
            container(2),
            container(1),
            plan(Target::Worktree("/a".into())),
            plan(Target::Worktree("/b".into())),
            plan(Target::Volume("data".into())),
        ];
        let crowds = crowds(&plans);
        assert_eq!(crowds[0], [0, 1]);
        assert!(crowds[2].starts_with(&[2, 3]), "{crowds:?}");
        assert!(!crowds[2].contains(&4) && !crowds[4].contains(&2), "the same one twice");
        assert_eq!(crowds[5..], [vec![5], vec![6], vec![7]]);
        let kinds = |crowd: &[usize]| crowd.iter().all(|index| (2..=4).contains(index));
        assert!(crowds[2..=4].iter().all(|crowd| kinds(crowd)), "{crowds:?}");
        run_all_quietly(&[], |_| panic!("nothing may run"));
    }

    #[test]
    fn a_later_kind_never_goes_first() {
        let plans = [container(1), plan(Target::Volume("data".into())), container(2)];
        assert_eq!(crowds(&plans), [[0], [1], [2]]);
    }

    #[test]
    fn there_is_a_limit() {
        let plans: Vec<Plan> = (0..MOST * 2).map(container).collect();
        let (running, most) = (Mutex::new(0), Mutex::new(0));
        run_all_quietly(&plans, |_| {
            let now = {
                let mut running = lock(&running);
                *running += 1;
                *running
            };
            let mut most = lock(&most);
            *most = now.max(*most);
            drop(most);
            thread::sleep(Duration::from_millis(100));
            *lock(&running) -= 1;
        });
        assert!((2..=MOST).contains(&*lock(&most)));
    }

    /// Many mixtures of kinds and repositories, some with plans that panic.
    #[test]
    fn no_mixture_lets_two_clash() {
        let mut seed = 1_u32;
        let mut random = |below: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) % below
        };
        for _ in 0..60 {
            let mut plans: Vec<Plan> = (0..random(40))
                .map(|index| match random(4) {
                    0 => plan(Target::Process { pid: random(9), started_at: None }),
                    1 => container(random(9) as usize),
                    2 => plan(Target::Volume(random(9).to_string())),
                    _ => {
                        let mut plan = plan(Target::Worktree(format!("/{index}").into()));
                        let project = format!("/project-{}", random(4)).into();
                        let worktree = worktree("fix");
                        plan.actions = vec![Action::RemoveWorktree { project, worktree }];
                        plan
                    }
                })
                .collect();
            if random(4) > 0 {
                plans.sort_by_key(|plan| format!("{:?}", plan.target));
            }
            let reach: Vec<Reach> = plans.iter().map(Reach::of).collect();
            let running: Mutex<Vec<usize>> = Mutex::default();
            let run = |index: usize, _: &mut dyn FnMut(usize)| {
                {
                    let mut running = lock(&running);
                    for other in running.iter() {
                        assert!(!reach[index].clashes(&reach[*other]), "{index} and {other}");
                    }
                    running.push(index);
                    assert!(running.len() <= MOST);
                }
                thread::sleep(Duration::from_micros(100 * (index as u64 % 5)));
                lock(&running).retain(|other| *other != index);
                assert!(index % 7 != 3, "oh no");
                Ok(())
            };
            let mut ended = vec![0; plans.len()];
            run_all(&plans, run, |index, event| {
                if let Event::Ended(result) = event {
                    ended[index] += 1;
                    assert_eq!(result.is_ok(), index % 7 != 3, "{index}");
                }
            });
            assert!(ended.iter().all(|times| *times == 1), "{ended:?}");
        }
    }

    #[test]
    fn tells_how_each_one_went() {
        let plans: Vec<Plan> = (0..MOST + 4).map(container).collect();
        let run = |index: usize, done: &mut dyn FnMut(usize)| {
            done(1);
            match index {
                1 => panic!("oh no"),
                2 => Err("It is needed".into()),
                _ => Ok(()),
            }
        };
        let mut told = vec![Vec::new(); plans.len()];
        run_all(&plans, run, |index, event| told[index].push(format!("{event:?}")));
        for (index, told) in told.iter().enumerate() {
            let end = match index {
                1 => "Ended(Err(\"Something went wrong\"))",
                2 => "Ended(Err(\"It is needed\"))",
                _ => "Ended(Ok(()))",
            };
            assert_eq!(told, &["Started", "Done(1)", end]);
        }
    }

    #[test]
    fn a_plan_waits_for_one_it_could_clash_with() {
        // No other test here has these targets, but they do share the turns.
        let one = plan(Target::Volume("one at a time".into()));
        let turn = Turn::wait_for(&one);
        let beside = Turn::wait_for(&plan(Target::Volume("another".into())));
        let got_it = Mutex::new(false);
        thread::scope(|scope| {
            scope.spawn(|| {
                let _turn = Turn::wait_for(&one);
                *lock(&got_it) = true;
            });
            thread::sleep(Duration::from_millis(200));
            drop(beside);
            assert!(!*lock(&got_it));
            drop(turn);
        });
        assert!(*lock(&got_it));
    }

    /// Whoever asks while a look runs may know of something that it missed.
    #[test]
    fn a_look_is_never_older_than_the_question() {
        let shared = Shared::new(1);
        let looks = Mutex::new(Vec::new());
        let look = |questions: &[u32]| {
            let number = {
                let mut looks = lock(&looks);
                looks.push(questions.to_vec());
                looks.len()
            };
            if number == 1 {
                shared.await_asking(3);
            }
            number
        };
        thread::scope(|scope| {
            let first = scope.spawn(|| *shared.look(&[1], look));
            shared.await_asking(1);
            let others = [2, 3].map(|question| {
                let (shared, look) = (&shared, &look);
                scope.spawn(move || *shared.look(&[question], look))
            });
            assert_eq!(first.join().unwrap(), 1);
            assert_eq!(others.map(|other| other.join().unwrap()), [2, 2], "one for both");
        });
        assert_eq!(*shared.look(&[4], look), 3, "nothing is kept");
        let mut looks = looks.into_inner().unwrap();
        looks[1].sort_unstable();
        assert_eq!(looks, [vec![1], vec![2, 3], vec![4]]);
    }

    #[test]
    fn few_do_not_wait_for_each_other() {
        let shared = Shared::new(2);
        let count = Mutex::new(0);
        let look = |_: &[()]| {
            *lock(&count) += 1;
            // Only ends if both can look at the same time.
            while *lock(&count) < 2 {
                thread::yield_now();
            }
        };
        thread::scope(|scope| {
            scope.spawn(|| shared.look(&[], look));
            shared.look(&[], look);
        });
        assert_eq!(*lock(&count), 2);
    }

    /// Two looks run, and three more ask: each gets one that knows its question.
    #[test]
    fn everyone_gets_an_answer_to_their_own_question() {
        let shared = Shared::new(2);
        let all_asked = OnceLock::new();
        let look = |questions: &[usize]| {
            all_asked.wait();
            questions.to_vec()
        };
        thread::scope(|scope| {
            let mut asking = Vec::new();
            for question in 0..5 {
                let (shared, look) = (&shared, &look);
                asking.push(scope.spawn(move || shared.look(&[question], look)));
                shared.await_asking(question + 1);
            }
            all_asked.set(()).unwrap();
            for (question, asked) in asking.into_iter().enumerate() {
                assert!(asked.join().unwrap().contains(&question));
            }
        });
    }

    #[test]
    fn a_look_that_panics_holds_up_nobody() {
        let shared: Shared<(), u32> = Shared::new(1);
        thread::scope(|scope| {
            let broken = scope.spawn(|| {
                shared.look(&[()], |_| {
                    shared.await_asking(2);
                    panic!("oh no")
                })
            });
            shared.await_asking(1);
            assert_eq!(*shared.look(&[()], |_| 2), 2);
            assert!(broken.join().is_err());
        });
    }
}
