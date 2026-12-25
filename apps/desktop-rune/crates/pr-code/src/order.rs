//! Sorts changed files for review and tells tests from code by their paths.
//! Mirrors `packages/shared/src/changedFileKind.ts` and `client-runtime/src/diffFileOrder.ts`.

use std::sync::LazyLock;

use regex::Regex;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Tier {
    Source,
    Test,
    Generated,
}

fn pattern(source: &str) -> Regex {
    Regex::new(source).expect("a valid pattern")
}

static GENERATED: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)(^zz_generated\.|\.generated\.|\.gen\.|\.(g|freezed)\.dart$|\.designer\.cs$|\.g(\.i)?\.cs$|\.pb\.((gw|validate)\.)?go$|\.connect\.go$|_easyjson\.go$|_generated\.(go|h|rs|swift|dart)$|\.(pb|grpc)\.swift$|\.pb(grpc|enum|json|server)?\.dart$|_pb2(_grpc)?\.pyi?$|_pb\.(js|ts|d\.ts|rb)$|\.pb-c\.[ch]$|\.pb\.(cc|h)$|\.min\.(js|css)$|\.([cm]?js|jsx|d\.[cm]?ts|css)\.map$|^wire_gen\.go$|^(\.terraform\.lock\.hcl|bun\.lockb?|cargo\.lock|composer\.lock|deno\.lock|flake\.lock|gemfile\.lock|go\.sum|go\.work\.sum|gradle\.lockfile|mix\.lock|module\.bazel\.lock|npm-shrinkwrap\.json|package-lock\.json|package\.resolved|packages\.lock\.json|pdm\.lock|pipfile\.lock|pixi\.lock|pnpm-lock\.yaml|podfile\.lock|poetry\.lock|pubspec\.lock|uv\.lock|yarn\.lock)$)",
    )
});
static GENERATED_DIR: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?i)(^|/)(__generated__|_generated|generated)/"));
/// Build output and snapshots go last whatever else their names say.
static OUTPUT: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(^|/)(__snapshots__|dist|build|vendor)/|\.snap$"));
/// Mocks, fixtures and snapshots. Case matters after a prefix: `MockClock.ts` is a mock,
/// `Mockup.ts` is not.
static MOCK: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i:\.snap$|\.(mocks?|fixtures?|stubs?|fakes?)\.[^.]+$|_(mocks?|fakes?)\.go$)|\.(approved|verified)\.(cs|csv|html|json|md|sql|txt|xml|ya?ml)$|^([Mm]ocks?|[Ff]ixtures?|[Ss]tubs?|[Ff]akes?)([-_.A-Z]|$)",
    )
});
static MOCK_DIR: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)(^|/)(__fixtures__|__mocks__|__snapshots__|fakes|fixtures?|mocks?|stubs|testdata|testfixtures)/",
    )
});
/// Case matters for class names: `FooTest.java` is a test, `Latest.java` is not.
static TEST: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i:\.(test|spec|e2e|eval|stories)\.[^.]+$|\.(test|spec)-d\.[cm]?[jt]sx?$|\.(cy|story)\.[cm]?[jt]sx?$|_(tests?|spec)\.[^.]+$|^test_.+\.py$|^tests\.(py|rs)$|\.tftest\.(hcl|json)$|^conftest\.py$|^(vitest|jest)\.setup\.[^.]+$|\.bats$|\.feature$|\.robot$|\.tests\.ps1$|^(test|spec)\.([cm]?[jt]s|[jt]sx)$|_unittests?\.(cc|cpp|cxx|mm|h|hpp)$)|((Tests?|Spec)\.(java|kt|kts|scala|groovy|cs|php|swift|m)|Tests?\.mm)$",
    )
});
static TEST_PATH: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i:(^|/)(__tests?__|cypress|e2e|evals|specs?|tests?)/|(^|/)unittests/(.*/)?[^/]+\.(cc|cpp|cxx|mm|h|hpp)$|(^|/)(ut|ft|unittests|localtests)_[^/]*/(.*/)?[^/]*(?-i:Tests?)\.(cc|cpp|cxx)$)|\.([A-Z][A-Za-z0-9]*)?Tests?/|(^|/)src/[a-z]\w*Test/((assets|groovy|java|kotlin|res|resources|scala)/|AndroidManifest\.xml$)",
    )
});

fn tier(path: &str) -> Tier {
    let name = path.rsplit('/').next().unwrap_or(path);
    if OUTPUT.is_match(path) || GENERATED.is_match(name) || GENERATED_DIR.is_match(path) {
        Tier::Generated
    } else if is_test(path) {
        Tier::Test
    } else {
        Tier::Source
    }
}

/// Tests and what supports them: mocks, fixtures, snapshots.
pub fn is_test(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let generated = GENERATED.is_match(name) || GENERATED_DIR.is_match(path);
    !generated
        && (MOCK.is_match(name)
            || MOCK_DIR.is_match(path)
            || TEST.is_match(name)
            || TEST_PATH.is_match(path))
}

/// Source, then tests, then generated files, with every folder kept together so the list reads
/// like the file tree.
pub fn for_review<F>(files: Vec<F>, path: impl Fn(&F) -> &str + Copy) -> Vec<F> {
    let mut ranked: Vec<(Tier, F)> =
        files.into_iter().map(|file| (tier(path(&file)), file)).collect();
    ranked.sort_by(|(left_tier, left), (right_tier, right)| {
        let folded = |file| path(file).to_lowercase();
        left_tier.cmp(right_tier).then_with(|| folded(left).cmp(&folded(right)))
    });
    together(ranked.into_iter().map(|(_, file)| file).collect(), path, 0)
}

fn together<F>(files: Vec<F>, path: impl Fn(&F) -> &str + Copy, depth: usize) -> Vec<F> {
    // The key ends in a slash for a folder.
    let mut groups: Vec<(String, Vec<F>)> = Vec::new();
    for file in files {
        let mut parts = path(&file).split_inclusive('/').skip(depth);
        let key = parts.next().unwrap_or_default().to_owned();
        match groups.iter_mut().find(|(name, _)| *name == key) {
            Some((_, group)) => group.push(file),
            None => groups.push((key, vec![file])),
        }
    }
    let grouped = groups.into_iter().flat_map(|(key, group)| {
        if key.ends_with('/') { together(group, path, depth + 1) } else { group }
    });
    grouped.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tests_follow_source_and_lockfiles_come_last() {
        let files = vec!["pnpm-lock.yaml", "src/b.test.ts", "src/b.ts", "lib/z.rs", "src/a/x.ts"];
        let ordered = for_review(files, |file| file);
        assert_eq!(
            ordered,
            ["lib/z.rs", "src/a/x.ts", "src/b.ts", "src/b.test.ts", "pnpm-lock.yaml"]
        );
    }

    #[test]
    fn names_that_only_look_like_tests_are_source() {
        for path in ["src/FooTest.java", "src/MockClock.ts", "Shop.Tests/a.cs", "e2e/a.ts"] {
            assert!(is_test(path), "{path}");
        }
        for path in ["src/Latest.java", "src/Mockup.ts", "src/speedTest/index.ts", "tests.lock"] {
            assert!(!is_test(path), "{path}");
        }
    }
}
