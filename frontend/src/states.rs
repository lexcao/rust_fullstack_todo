use std::rc::Rc;

use chrono::Utc;
use gloo::storage::{LocalStorage, Storage};
use yew::Reducible;

use common::model::{TodoResponse, TodoStatus, UpdateTodoRequest};

#[derive(Clone)]
pub enum TodoAction {
    Add(String),
    Update(i32, UpdateTodoRequest),
    ClearDeleted,
    Refresh,
}

#[derive(PartialEq, Clone)]
pub struct TodoState {
    pub locals: Vec<TodoResponse>,
    pub refresh: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TodoContext {
    pub enable_remote: bool,
}

impl TodoState {
    pub fn save_to_local(&self) {
        LocalStorage::set(KEY, self.locals.clone())
            .expect("failed to save");
    }
}

const KEY: &str = "rust_fullstack_todo.todos";

impl Default for TodoState {
    fn default() -> Self {
        Self {
            locals: LocalStorage::get(KEY).unwrap_or_else(|_| Vec::new()),
            refresh: true,
        }
    }
}

impl Reducible for TodoState {
    type Action = TodoAction;

    fn reduce(self: Rc<Self>, action: Self::Action) -> Rc<Self> {
        let next = match action {
            TodoAction::Add(content) => {
                let mut locals = self.locals.clone();
                let todo = create_todo(next_id(&locals), &content);
                locals.insert(0, todo);

                locals
            }
            TodoAction::Update(id, update) => {
                let mut locals = self.locals.clone();
                if let Some(index) = locals.iter().position(|it| it.id == id) {
                    if let Some(content) = update.content {
                        locals[index].content = content;
                    }
                    if let Some(status) = update.status {
                        locals[index].status = status;
                    }
                    locals[index].updated_at = Utc::now();
                }

                locals
            }
            TodoAction::ClearDeleted => {
                self.locals.clone()
                    .into_iter()
                    .filter(|it| it.status != TodoStatus::Deleted)
                    .collect()
            }
            _ => { self.locals.clone() }
        };

        Rc::new(Self {
            locals: next,
            refresh: !self.refresh,
        })
    }
}

/// 本地任务的新 id：取现有最大 id + 1。
/// 之前用列表长度，清空回收站后会和已有任务撞 id。
fn next_id(locals: &[TodoResponse]) -> i32 {
    locals.iter().map(|it| it.id).max().map_or(0, |max| max + 1)
}

fn create_todo(id: i32, content: &str) -> TodoResponse {
    TodoResponse {
        namespace: "local".to_string(),
        id,
        status: TodoStatus::Todo,
        content: content.to_string(),
        created_at: Utc::now(),
        updated_at: Utc::now(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn todo(id: i32, status: TodoStatus) -> TodoResponse {
        TodoResponse { status, ..create_todo(id, "t") }
    }

    #[test]
    fn next_id_starts_at_zero() {
        assert_eq!(next_id(&[]), 0);
    }

    #[test]
    fn next_id_does_not_collide_after_clearing() {
        // 0,1,2 -> 删除 1 -> 剩 0,2；用长度会得到 2（撞 id），应得到 3
        let locals = vec![todo(2, TodoStatus::Todo), todo(0, TodoStatus::Done)];
        assert_eq!(next_id(&locals), 3);
    }

    #[test]
    fn reduce_add_on_empty_list_uses_id_zero() {
        let state = Rc::new(TodoState {
            locals: Vec::new(),
            refresh: false,
        });
        let next = state.reduce(TodoAction::Add("buy milk".to_string()));
        assert_eq!(next.locals.len(), 1);
        assert_eq!(next.locals[0].id, 0);
        assert_eq!(next.locals[0].status, TodoStatus::Todo);
        assert_eq!(next.locals[0].content, "buy milk");
    }

    #[test]
    fn reduce_add_inserts_at_head_with_next_id() {
        let locals = vec![todo(2, TodoStatus::Done), todo(0, TodoStatus::Archived)];
        let expected_id = next_id(&locals);
        let state = Rc::new(TodoState {
            locals: locals.clone(),
            refresh: false,
        });
        let next = state.reduce(TodoAction::Add("new task".to_string()));
        assert_eq!(expected_id, 3);
        assert_eq!(next.locals.len(), 3);
        assert_eq!(next.locals[0].id, expected_id);
        assert_eq!(next.locals[0].status, TodoStatus::Todo);
        assert_eq!(next.locals[0].content, "new task");
        assert_eq!(next.locals[1].id, 2);
        assert_eq!(next.locals[1].status, TodoStatus::Done);
        assert_eq!(next.locals[2].id, 0);
        assert_eq!(next.locals[2].status, TodoStatus::Archived);
    }

    #[test]
    fn reduce_update_existing_changes_content_status_and_updated_at() {
        let past = chrono::DateTime::<Utc>::from_timestamp(1_577_836_800, 0).unwrap();
        let mut target = todo(7, TodoStatus::Todo);
        target.content = "before".to_string();
        target.created_at = past;
        target.updated_at = past;
        let other = todo(8, TodoStatus::Done);

        let state = Rc::new(TodoState {
            locals: vec![target, other.clone()],
            refresh: false,
        });
        let next = state.reduce(TodoAction::Update(
            7,
            UpdateTodoRequest {
                content: Some("after".to_string()),
                status: Some(TodoStatus::Archived),
            },
        ));

        assert_eq!(next.locals.len(), 2);
        assert_eq!(next.locals[0].id, 7);
        assert_eq!(next.locals[0].content, "after");
        assert_eq!(next.locals[0].status, TodoStatus::Archived);
        assert!(next.locals[0].updated_at > past);
        assert_eq!(next.locals[0].created_at, past);
        assert_eq!(next.locals[1], other);
    }

    #[test]
    fn reduce_update_missing_id_keeps_content_status_and_updated_at() {
        let past = chrono::DateTime::<Utc>::from_timestamp(1_577_836_800, 0).unwrap();
        let mut kept = todo(7, TodoStatus::Todo);
        kept.content = "before".to_string();
        kept.updated_at = past;
        let snapshot = kept.clone();

        let state = Rc::new(TodoState {
            locals: vec![kept],
            refresh: true,
        });
        let next = state.reduce(TodoAction::Update(
            99,
            UpdateTodoRequest {
                content: Some("after".to_string()),
                status: Some(TodoStatus::Deleted),
            },
        ));

        assert_eq!(next.locals.len(), 1);
        assert_eq!(next.locals[0].content, snapshot.content);
        assert_eq!(next.locals[0].status, snapshot.status);
        assert_eq!(next.locals[0].updated_at, snapshot.updated_at);
    }

    #[test]
    fn reduce_clear_deleted_keeps_other_statuses() {
        let state = Rc::new(TodoState {
            locals: vec![
                todo(1, TodoStatus::Todo),
                todo(2, TodoStatus::Done),
                todo(3, TodoStatus::Archived),
                todo(4, TodoStatus::Deleted),
            ],
            refresh: false,
        });
        let next = state.reduce(TodoAction::ClearDeleted);
        assert_eq!(
            next.locals
                .iter()
                .map(|it| (it.id, it.status))
                .collect::<Vec<_>>(),
            vec![
                (1, TodoStatus::Todo),
                (2, TodoStatus::Done),
                (3, TodoStatus::Archived),
            ]
        );
    }

    #[test]
    fn reduce_refresh_keeps_locals_and_flips_flag() {
        let locals = vec![todo(1, TodoStatus::Todo), todo(2, TodoStatus::Deleted)];
        for refresh in [false, true] {
            let state = Rc::new(TodoState {
                locals: locals.clone(),
                refresh,
            });
            let next = state.reduce(TodoAction::Refresh);
            assert_eq!(next.locals, locals);
            assert_eq!(next.refresh, !refresh);
        }
    }
}
