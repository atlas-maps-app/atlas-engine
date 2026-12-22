//! A budget is a contract about every number in it, not about the first two.
#![forbid(unsafe_code)]

use atlas_measure::{Budget, BudgetViolation, FrameStats};

/// Lowers one limit by one.
type Tighten = fn(&mut Budget);

#[test]
fn every_field_of_a_budget_is_checked() {
    // A frame in which every budgeted number is different, and the budget
    // that it meets exactly: a limit is the largest value that is allowed.
    let frame = FrameStats {
        draw_calls: 11,
        pipeline_binds: 12,
        push_constant_bytes: 13,
        upload_bytes: 14,
        gpu_mem_bytes: 15,
        heap_allocs: 16,
        pipelines_created: 17,
        ..Default::default()
    };
    let exact = Budget {
        max_draw_calls: 11,
        max_pipeline_binds: 12,
        max_push_constant_bytes: 13,
        max_upload_bytes: 14,
        max_gpu_mem_bytes: 15,
        max_heap_allocs: 16,
        max_pipelines_created: 17,
    };
    assert_eq!(exact.check(&frame), Ok(()), "a frame that meets every limit exactly is within budget");

    // One less, in each field on its own, is a violation of that field. No
    // `..` in the pattern: a new field has to be added here to compile.
    let Budget {
        max_draw_calls: _,
        max_pipeline_binds: _,
        max_push_constant_bytes: _,
        max_upload_bytes: _,
        max_gpu_mem_bytes: _,
        max_heap_allocs: _,
        max_pipelines_created: _,
    } = exact;
    let fields: [(&str, u64, Tighten); 7] = [
        ("draw_calls", 11, |b| b.max_draw_calls -= 1),
        ("pipeline_binds", 12, |b| b.max_pipeline_binds -= 1),
        ("push_constant_bytes", 13, |b| b.max_push_constant_bytes -= 1),
        ("upload_bytes", 14, |b| b.max_upload_bytes -= 1),
        ("gpu_mem_bytes", 15, |b| b.max_gpu_mem_bytes -= 1),
        ("heap_allocs", 16, |b| b.max_heap_allocs -= 1),
        ("pipelines_created", 17, |b| b.max_pipelines_created -= 1),
    ];
    for (what, value, tighten) in fields {
        let mut budget = exact;
        tighten(&mut budget);
        let found = budget.check(&frame);
        assert_eq!(found, Err(BudgetViolation { what, value, limit: value - 1 }), "one {what} too many");
        let message = found.unwrap_err().to_string();
        assert_eq!(message, format!("budget exceeded: {what} = {value} > {}", value - 1));
    }
}
