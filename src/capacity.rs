//! Admission and storage budgets for the small demo and a larger isolated deployment.
use std::sync::OnceLock;

#[derive(Clone, Copy)]
pub(crate) struct Capacity {
    pub sessions: i64,
    pub starts_per_minute: i64,
    pub rooms: i64,
    pub database_pages: u32,
}

const DEMO: Capacity = Capacity {
    sessions: 2_000,
    starts_per_minute: 120,
    rooms: 384,
    database_pages: 65_536,
};
const EXTENDED: Capacity = Capacity {
    sessions: 120_000,
    starts_per_minute: 20_000,
    rooms: 1_200,
    database_pages: 4_194_304,
};

static ACTIVE: OnceLock<Capacity> = OnceLock::new();

fn named(name: &str) -> Result<Capacity, &'static str> {
    match name {
        "demo" => Ok(DEMO),
        "extended" => Ok(EXTENDED),
        _ => Err("LINEHOLT_CAPACITY must be demo or extended"),
    }
}

fn storage_limit(mut capacity: Capacity, mib: &str) -> Result<Capacity, &'static str> {
    let value = mib
        .parse::<u32>()
        .ok()
        .filter(|v| (256..=16_384).contains(v))
        .ok_or("LINEHOLT_DB_MAX_MIB must be between 256 and 16384")?;
    capacity.database_pages = value * 256;
    Ok(capacity)
}
pub(crate) fn configure() -> Result<(), Box<dyn std::error::Error>> {
    let capacity = match std::env::var("LINEHOLT_CAPACITY") {
        Ok(name) => named(&name)?,
        Err(std::env::VarError::NotPresent) => DEMO,
        Err(error) => return Err(error.into()),
    };
    let capacity = match std::env::var("LINEHOLT_DB_MAX_MIB") {
        Ok(mib) => storage_limit(capacity, &mib)?,
        Err(std::env::VarError::NotPresent) => capacity,
        Err(error) => return Err(error.into()),
    };
    ACTIVE
        .set(capacity)
        .map_err(|_| "Capacity was already configured".into())
}

pub(crate) fn current() -> Capacity {
    ACTIVE.get().copied().unwrap_or(DEMO)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capacity_profiles_have_finite_admission_and_storage_bounds() {
        let demo = named("demo").unwrap();
        assert_eq!(
            (
                demo.sessions,
                demo.starts_per_minute,
                demo.rooms,
                demo.database_pages
            ),
            (2_000, 120, 384, 65_536)
        );
        let large = named("extended").unwrap();
        assert_eq!(
            (
                large.sessions,
                large.starts_per_minute,
                large.rooms,
                large.database_pages
            ),
            (120_000, 20_000, 1_200, 4_194_304)
        );
        assert!(named("unlimited").is_err());
        let capped = storage_limit(demo, "2048").unwrap();
        assert_eq!(capped.database_pages, 524288);
        assert_eq!(
            (capped.sessions, capped.starts_per_minute, capped.rooms),
            (demo.sessions, demo.starts_per_minute, demo.rooms)
        );
        assert!(storage_limit(demo, "255").is_err());
        assert!(storage_limit(demo, "16385").is_err());
    }
}
