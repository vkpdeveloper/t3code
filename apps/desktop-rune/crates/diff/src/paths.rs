//! What a changed file's path says about it.

use std::cmp::Ordering;

/// Orders paths as a file list does: ignoring case, and `file2` before `file10`.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut left, mut right) = (a.chars().peekable(), b.chars().peekable());
    loop {
        let (Some(&l), Some(&r)) = (left.peek(), right.peek()) else {
            return left.peek().is_some().cmp(&right.peek().is_some()).then_with(|| a.cmp(b));
        };
        if l.is_ascii_digit() && r.is_ascii_digit() {
            let number = |side: &mut std::iter::Peekable<std::str::Chars<'_>>| {
                let mut digits = String::new();
                while let Some(digit) = side.next_if(char::is_ascii_digit) {
                    digits.push(digit);
                }
                digits.trim_start_matches('0').to_owned()
            };
            let (l, r) = (number(&mut left), number(&mut right));
            match l.len().cmp(&r.len()).then_with(|| l.cmp(&r)) {
                Ordering::Equal => continue,
                unequal => return unequal,
            }
        }
        match l.to_lowercase().cmp(r.to_lowercase()) {
            Ordering::Equal => {
                left.next();
                right.next();
            }
            unequal => return unequal,
        }
    }
}

const TEST_FOLDERS: &[&str] = &[
    "__tests__",
    "__test__",
    "cypress",
    "e2e",
    "evals",
    "spec",
    "specs",
    "test",
    "tests",
    "__fixtures__",
    "__mocks__",
    "__snapshots__",
    "fakes",
    "fixture",
    "fixtures",
    "mock",
    "mocks",
    "stubs",
    "testdata",
    "testfixtures",
];

/// Tests and what supports them (mocks, fixtures, snapshots), by the naming rules in
/// `packages/shared/src/changedFileKind.ts`.
pub fn is_test(path: &str) -> bool {
    let (folders, name) = path.rsplit_once('/').unwrap_or(("", path));
    if folders.split('/').any(|folder| {
        TEST_FOLDERS.contains(&folder.to_lowercase().as_str())
            || folder
                .rsplit_once('.')
                .is_some_and(|(_, end)| end.ends_with("Test") || end.ends_with("Tests"))
    }) {
        return true;
    }
    let lower = name.to_lowercase();
    let (stem, extension) = lower.rsplit_once('.').unwrap_or((&lower, ""));
    let after_dot = stem.rsplit_once('.').map_or("", |(_, end)| end);
    if matches!(
        after_dot,
        "test"
            | "spec"
            | "e2e"
            | "eval"
            | "stories"
            | "story"
            | "cy"
            | "test-d"
            | "spec-d"
            | "mock"
            | "mocks"
            | "fixture"
            | "fixtures"
            | "stub"
            | "stubs"
            | "fake"
            | "fakes"
    ) || matches!(extension, "snap" | "bats" | "feature" | "robot")
    {
        return true;
    }
    if ["_test", "_tests", "_spec"].iter().any(|end| stem.ends_with(end)) && !extension.is_empty() {
        return true;
    }
    if (extension == "py" && (stem.starts_with("test_") || matches!(stem, "tests" | "conftest")))
        || (extension == "rs" && stem == "tests")
        || matches!(stem, "vitest.setup" | "jest.setup")
    {
        return true;
    }
    // `FooTest.java` is a test class and `Latest.java` is not, so case matters here.
    let class = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    matches!(extension, "java" | "kt" | "kts" | "scala" | "groovy" | "cs" | "php" | "swift" | "m")
        && ["Test", "Tests", "Spec"].iter().any(|end| class.ends_with(end))
}

pub fn is_image(path: &str) -> bool {
    let extension = path.rsplit_once('.').map_or("", |(_, end)| end).to_ascii_lowercase();
    matches!(
        extension.as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "bmp" | "ico" | "heic" | "heif"
    )
}

pub fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

pub fn join(folder: &str, path: &str) -> String {
    format!("{}/{path}", folder.trim_end_matches('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_case_sort_as_people_read_them() {
        let mut paths = ["src/b.ts", "src/File10.ts", "src/file2.ts", "a.ts", "src/file02b.ts"];
        paths.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(paths, ["a.ts", "src/b.ts", "src/file2.ts", "src/file02b.ts", "src/File10.ts"]);
    }

    #[test]
    fn tests_are_told_from_code() {
        for path in [
            "src/a.test.ts",
            "tests/a.rs",
            "pkg/a_test.go",
            "FooTest.java",
            "x/__mocks__/a.ts",
            "test_a.py",
        ] {
            assert!(is_test(path), "{path}");
        }
        for path in ["src/latest.ts", "Latest.java", "src/contest.rs", "src/testing/a.ts", "a.ts"] {
            assert!(!is_test(path), "{path}");
        }
    }
}
