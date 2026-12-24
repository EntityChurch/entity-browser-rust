//! What the Notifications window shows, from the records — pure, so a native test holds it.

use crate::base::notice_record::{NoticeRecord, Opens};

/// Where one notification stands for the person (S4: one vocabulary, a stable `word` a gate reads).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    New,
    Read,
    Dismissed,
}

impl Standing {
    pub fn of(r: &NoticeRecord) -> Standing {
        if r.dismissed {
            Standing::Dismissed
        } else if r.seen {
            Standing::Read
        } else {
            Standing::New
        }
    }

    /// The stable word (`data-mark`).
    pub fn word(self) -> &'static str {
        match self {
            Standing::New => "new",             // i18n-ignore — DOM hook
            Standing::Read => "read",           // i18n-ignore — DOM hook
            Standing::Dismissed => "dismissed", // i18n-ignore — DOM hook
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Standing::New => "notice.state.new",
            Standing::Read => "notice.state.read",
            Standing::Dismissed => "notice.state.dismissed",
        }
    }
}

/// One row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub kind: String,
    pub key: String,
    pub title: String,
    pub body: String,
    pub count: u64,
    pub at_ms: u64,
    pub standing: Standing,
    /// Does *Open* go anywhere?
    pub opens: bool,
}

/// The window's whole view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationsView {
    pub rows: Vec<Row>,
    /// Is anything new — *Mark all as read* has something to do.
    pub any_new: bool,
    /// Is anything dismissed — *Delete dismissed* has something to do.
    pub any_dismissed: bool,
}

/// The records (newest first, as `read_all` answers them) as rows.
pub fn view(records: &[NoticeRecord]) -> NotificationsView {
    let rows: Vec<Row> = records
        .iter()
        .map(|r| Row {
            kind: r.kind.clone(),
            key: r.key.clone(),
            title: r.title.clone(),
            body: r.body.clone(),
            count: r.count,
            at_ms: r.at_ms,
            standing: Standing::of(r),
            opens: r.opens != Opens::Nothing,
        })
        .collect();
    NotificationsView {
        any_new: rows.iter().any(|r| r.standing == Standing::New),
        any_dismissed: rows.iter().any(|r| r.standing == Standing::Dismissed),
        rows,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::notice_record::Raise;

    #[test]
    fn each_record_is_a_row_with_where_it_stands() {
        let raise = |key: &str, opens: Opens| Raise {
            kind: "chat".into(),
            key: key.into(),
            title: "T".into(),
            body: "B".into(),
            opens,
            count: 1,
            seen: false,
        };
        let new = NoticeRecord::raised(None, &raise("a", Opens::Chat { peer: "P".into() }), 3);
        let mut read = NoticeRecord::raised(None, &raise("b", Opens::Nothing), 2);
        read.seen = true;
        let mut gone = NoticeRecord::raised(None, &raise("c", Opens::Nothing), 1);
        gone.dismissed = true;
        let v = view(&[new, read, gone]);
        let standings: Vec<_> = v.rows.iter().map(|r| r.standing).collect();
        assert_eq!(standings, vec![Standing::New, Standing::Read, Standing::Dismissed]);
        assert_eq!(v.rows.iter().map(|r| r.opens).collect::<Vec<_>>(), vec![true, false, false]);
        assert!(v.any_new && v.any_dismissed);
        assert!(!view(&[]).any_new);
    }
}
