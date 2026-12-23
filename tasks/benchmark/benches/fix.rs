//! Criterion benchmark for strict autofix of pinned real-world inputs.

use std::time::Duration;

use oxstyle::{LintSettings, lint_source, runner::FixMode};
use oxstyle_benchmark::{
    BenchmarkId, Criterion, black_box, config_for, criterion_group, criterion_main, inputs,
};

fn bench_fix(criterion: &mut Criterion) {
    let mut group = criterion.benchmark_group("fix");
    // Real-world inputs are large; keep warmup and measurement short so local
    // benchmark runs stay practical.
    group.sample_size(10);
    group.warm_up_time(Duration::from_secs(1));
    group.measurement_time(Duration::from_secs(5));

    for file in inputs() {
        let id = BenchmarkId::from_parameter(&file.name);
        let source = file.source;
        let syntax = file.syntax;
        let config = config_for(syntax);

        group.bench_function(id, |b| {
            b.iter(|| {
                let linted = lint_source(
                    &source,
                    None,
                    &config,
                    LintSettings {
                        custom_syntax: Some(syntax),
                        fix: Some(FixMode::Strict),
                        ..LintSettings::default()
                    },
                );
                // Keep the result observable so the optimizer cannot drop the pass.
                black_box(&linted);
            });
        });
    }

    group.finish();
}

criterion_group!(fix, bench_fix);
criterion_main!(fix);
