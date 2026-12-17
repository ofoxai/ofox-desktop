//! Additional paid work is fail-closed. Existing reservations do not become
//! free budget merely because their final receipts have not arrived.
use rust_decimal::Decimal;
pub fn slots(
    limit: Decimal,
    settled: Decimal,
    held: Decimal,
    required: Decimal,
    unit: Option<Decimal>,
    attempts: usize,
) -> u8 {
    let Some(unit) = unit.filter(|v| *v >= Decimal::ZERO) else {
        return 0;
    };
    if [limit, settled, held, required]
        .iter()
        .any(Decimal::is_sign_negative)
    {
        return 0;
    }
    let Some(mut total) = settled
        .checked_add(held)
        .and_then(|s| s.checked_add(required))
    else {
        return 0;
    };
    let mut n = 0;
    for _ in attempts..2 {
        let Some(next) = total.checked_add(unit).filter(|v| *v <= limit) else {
            break;
        };
        total = next;
        n += 1;
    }
    n
}
pub fn comparable(kind: &str, complete: bool, registered: bool, motion_checked: bool) -> bool {
    complete && registered && (!matches!(kind, "camera" | "drift") || motion_checked)
}
pub fn better(previous: (u8, u32), new: (u8, u32)) -> bool {
    new < previous
}
pub fn strategy(kind: &str, attempt: u8) -> Option<&'static str> {
    Some(match (kind,attempt){
        ("camera",1)=>"Block the approved camera move on a single straight track. Follow its stated direction and scale. Keep the entire subject inside frame.",
        ("camera",2)=>"Lock the lens and anchor the subject center. Interpolate a smooth, constrained move to the storyboard's requested final framing, then settle.",
        ("drift",1)=>"Lock the camera to a rigid tripod. Keep the subject silhouette stationary.",
        ("drift",2)=>"Use a fixed camera and subject. Animate only the key light; keep both frame edges and center anchored.",
        ("shape",1)=>"Treat the subject as one rigid body with fixed proportions. Keep its contour exactly as in the approved still.",
        ("shape",2)=>"Freeze subject geometry and perspective. Keep all motion in the background with a shallow depth of field.",
        ("appearance",1)=>"Use only the subject and surfaces shown in the approved still. Preserve material and original silhouette; omit extra objects.",
        ("appearance",2)=>"Use diffuse studio light to limit reflections. Hold subject geometry and existing markings constant.",
        ("short",1)=>"Fill the entire requested duration as one continuous take. Never cut or fade out early.",
        ("short",2)=>"Begin and end on clear sustained holds, with a controlled action in the middle. Maintain the full duration.",
        _=>return None,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn video_repair_protects_remaining_costs_and_limits_to_two_even_across_restarts() {
        let count = |c: Option<i64>, n| {
            slots(
                12.into(),
                5.into(),
                2.into(),
                4.into(),
                c.map(|x| Decimal::new(x, 2)),
                n,
            )
        };
        assert_eq!(count(Some(101), 0), 0);
        assert_eq!(count(Some(100), 0), 1);
        assert_eq!(count(Some(50), 0), 2);
        assert_eq!(count(Some(40), 1), 1);
        assert_eq!(count(Some(40), 2), 0);
        assert_eq!(count(None, 0), 0);
        assert_eq!(count(Some(-1), 0), 0);
        assert_eq!(
            slots(
                Decimal::MAX,
                Decimal::MAX,
                Decimal::ONE,
                0.into(),
                Some(Decimal::ONE),
                0
            ),
            0
        );
    }
    #[test]
    fn video_repair_keeps_incumbent_when_motion_or_registration_is_unknown() {
        assert!(!comparable("camera", true, true, false));
        assert!(!comparable("drift", true, false, true));
        assert!(!comparable("short", false, true, true));
        assert!(!comparable("appearance", true, false, false));
        assert!(!comparable("shape", true, false, false));
        assert!(comparable("shape", true, true, false));
        assert!(comparable("camera", true, true, true));
    }
    #[test]
    fn video_repair_preserves_ties_and_never_pays_for_local_adjustments() {
        assert!(better((2, 19000), (1, 31000)));
        assert!(better((2, 19000), (2, 18000)));
        assert!(!better((1, 19000), (1, 19000)));
        assert!(!better((1, 19000), (2, 12000)));
        for issue in [
            "audio",
            "subtitle",
            "jump",
            "light",
            "flicker",
            "lettering",
            "unknown",
        ] {
            assert!(strategy(issue, 1).is_none());
        }
        for issue in ["camera", "drift", "shape", "appearance", "short"] {
            assert_ne!(strategy(issue, 1).unwrap(), strategy(issue, 2).unwrap());
            assert!(strategy(issue, 3).is_none());
        }
    }
}
