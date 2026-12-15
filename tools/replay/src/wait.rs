//! Чего у проверяемого редактора ещё нет: список лежит в итоге записи рядом с наблюдаемым
//! (`ждёт.txt`), и сравнение называет каждую строку, а не молчит о ней.

use std::fmt::{self, Display, Formatter};

/// Чего нет.
#[derive(Clone, Debug, PartialEq)]
pub enum What<Name = String> {
    /// Запись исполнена до этого шага; `начало` - не исполнялась.
    Step(Name),
    /// Поле наблюдаемого.
    Field(Name),
    /// Поле с этого шага, пока оно прежнее: поле, шаг.
    At(Name, Name),
    /// Работа в поле `работы`.
    Job(Name),
    /// Кадр; `*` - все кадры записи.
    Shot(Name),
    /// Место кадров: левый, верхний, правый и нижний края.
    Place([usize; 4]),
}

impl What<&str> {
    pub fn owned(&self) -> What {
        match *self {
            What::Step(step) => What::Step(step.into()),
            What::Field(name) => What::Field(name.into()),
            What::At(name, step) => What::At(name.into(), step.into()),
            What::Job(name) => What::Job(name.into()),
            What::Shot(name) => What::Shot(name.into()),
            What::Place(sides) => What::Place(sides),
        }
    }
}

/// Чего нет, задача плана, с которой появится, и пояснение.
#[derive(Clone, Debug, PartialEq)]
pub struct Wait {
    pub what: What,
    pub task: String,
    pub reason: String,
}

impl Display for Wait {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        let Wait { task, reason, .. } = self;
        match &self.what {
            What::Step(step) => write!(f, "шаг\t{step}")?,
            What::Field(name) => write!(f, "поле\t{name}")?,
            What::At(name, step) => write!(f, "поле с шага\t{name}\t{step}")?,
            What::Job(name) => write!(f, "работа\t{name}")?,
            What::Shot(name) => write!(f, "кадр\t{name}")?,
            What::Place([left, top, right, bottom]) => {
                write!(f, "место\t{left} {top} {right} {bottom}")?;
            }
        }

        write!(f, "\t{task}\t{reason}")
    }
}

impl Wait {
    /// Список из `ждёт.txt`.
    pub(crate) fn parse(text: &str) -> Result<Vec<Wait>, String> {
        let line = |line: &str| Self::line(line).ok_or_else(|| format!("не разобрано: {line}"));

        text.lines().map(line).collect()
    }

    fn line(line: &str) -> Option<Wait> {
        let words: Vec<&str> = line.split('\t').collect();
        let (what, task, reason) = match words[..] {
            ["шаг", step, task, reason] => (What::Step(step.into()), task, reason),
            ["поле", name, task, reason] => (What::Field(name.into()), task, reason),
            ["поле с шага", name, step, task, reason] => {
                (What::At(name.into(), step.into()), task, reason)
            }
            ["работа", name, task, reason] => (What::Job(name.into()), task, reason),
            ["кадр", name, task, reason] => (What::Shot(name.into()), task, reason),
            ["место", sides, task, reason] => {
                let sides: Option<Vec<usize>> =
                    sides.split(' ').map(|it| it.parse().ok()).collect();

                (What::Place(sides?.try_into().ok()?), task, reason)
            }
            _ => return None,
        };

        Some(Wait {
            what,
            task: task.into(),
            reason: reason.into(),
        })
    }

    /// Словами для рассказа о сравнении.
    pub(crate) fn told(&self) -> String {
        let Wait { task, reason, .. } = self;
        let what = match &self.what {
            What::Step(step) => format!("с шага `{step}`"),
            What::Field(name) => format!("поле {name}"),
            What::At(name, step) => format!("поле {name} с шага `{step}`, пока не сменится"),
            What::Job(name) => format!("работа {name}"),
            What::Shot(name) => format!("кадр {name}"),
            What::Place(_) => "место в кадрах".into(),
        };

        format!("ждёт {task}: {what} - {reason}")
    }
}
