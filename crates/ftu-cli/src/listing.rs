//! `sports` and `equipment`.

use anyhow::Result;

use crate::context::Context;

pub async fn sports(context: Context) -> Result<()> {
    for sport in context.client().await?.sports().await? {
        if sport.is_selectable() {
            println!("{:>3}  {}", sport.id, sport.label);
        }
    }
    Ok(())
}

pub async fn equipment(context: Context) -> Result<()> {
    for item in context.client().await?.equipment().await? {
        if item.is_active {
            println!("{:<12} {}", item.equipment_type.label, item.label);
        }
    }
    Ok(())
}
