#!/usr/bin/env python3
"""Проверяет разбор литералов в texts.py на образцах."""
import re
import sys
import unittest

sys.dont_write_bytecode = True
import texts


class Literals(unittest.TestCase):
    def check(self, source, *expected):
        self.assertEqual(texts.find_literals(source), list(expected))

    def test_plain_and_raw_literals_are_found_with_their_lines(self):
        self.check('let a = "да";\nlet b = r#"и "нет""#;', (1, 'да'), (2, 'и "нет"'))
        self.check('let a = "x\\"да";\nlet c = \'"\';\nlet b = "нет";', (1, 'x\\"да'), (3, 'нет'))
        self.check('let a = "one";')

    def test_line_after_a_long_literal_is_right(self):
        self.check('let a = "раз\nдва";\nlet b = "три";', (1, 'раз\nдва'), (3, 'три'))

    def test_literals_are_found_by_another_pattern(self):
        source = 'let a = "one";\nlet b = "два";'
        self.assertEqual(texts.find_literals(source, re.compile('[a-z]')), [(1, 'one')])

    def test_comments_are_skipped(self):
        self.check('// "да"\n/* "да"\n"да" */ let a = "нет";', (3, 'нет'))

    def test_journal_is_skipped_up_to_its_end(self):
        self.check('log!("да {}", name("да")); let a = "нет";', (1, 'нет'))
        self.check('debug_log!("git", "да {}", name("да")); let a = "нет";', (1, 'нет'))

    def test_test_code_is_skipped_up_to_its_end(self):
        self.check('#[cfg(test)]\nmod tests { fn a() { let a = "да"; } }\nlet b = "нет";', (3, 'нет'))
        self.check('#[cfg(test)]\nconst A: &str = "да";\nconst B: &str = "нет";', (3, 'нет'))


class Problems(unittest.TestCase):
    def problems(self, path, text):
        return [offset for offset, _ in texts.text_problems(path, text)]

    def test_first_person_is_found(self):
        self.assertEqual(self.problems(texts.RUSSIAN_PATH + 'mod.rs', 'Сейчас ищу файл'), [7])
        self.assertEqual(self.problems(texts.ENGLISH_PATH + 'mod.rs', 'Now we search'), [4])
        self.assertEqual(self.problems(texts.RUSSIAN_PATH + 'mod.rs', 'Поиск файла…'), [])

    def test_other_alphabet_is_found(self):
        self.assertEqual(self.problems(texts.RUSSIAN_PATH + 'mod.rs', 'Файл Settings'), [5])
        self.assertEqual(self.problems(texts.RUSSIAN_PATH + 'mod.rs', 'Файл {name} из Git'), [])
        self.assertEqual(self.problems(texts.ENGLISH_PATH + 'mod.rs', 'File и'), [5])


if __name__ == '__main__':
    unittest.main()
