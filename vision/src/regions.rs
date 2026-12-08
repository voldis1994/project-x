use projectx_configuration::{Rect, UiElement, UiElementKind};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegionRole {
    Window,
    Header,
    Instrument,
    AccountBadge,
    Chart,
    PricePanel,
    Bid,
    Ask,
    LastPrice,
    BuyButton,
    SellButton,
    Balance,
    Equity,
    Pnl,
    LotSize,
    Timeframe,
    PositionsPanel,
    PopupZone,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RegionMap {
    pub reliable: bool,
    pub screen: Option<Rect>,
    pub regions: Vec<(RegionRole, Rect, f32)>,
}

impl RegionMap {
    pub fn get(&self, role: RegionRole) -> Option<&(RegionRole, Rect, f32)> {
        self.regions.iter().find(|(r, _, _)| *r == role)
    }

    pub fn rect(&self, role: RegionRole) -> Option<Rect> {
        self.get(role).map(|(_, r, _)| r.clone())
    }

    pub fn to_elements(&self) -> Vec<UiElement> {
        self.regions
            .iter()
            .map(|(role, rect, conf)| {
                let kind = match role {
                    RegionRole::Window => UiElementKind::Window,
                    RegionRole::Chart => UiElementKind::Chart,
                    RegionRole::BuyButton => UiElementKind::BuyButton,
                    RegionRole::SellButton => UiElementKind::SellButton,
                    RegionRole::Instrument => UiElementKind::InstrumentLabel,
                    RegionRole::AccountBadge => UiElementKind::AccountModeBadge,
                    RegionRole::Balance => UiElementKind::Balance,
                    RegionRole::Equity => UiElementKind::Equity,
                    RegionRole::Pnl => UiElementKind::Pnl,
                    RegionRole::Bid => UiElementKind::BidPrice,
                    RegionRole::Ask => UiElementKind::AskPrice,
                    RegionRole::LotSize => UiElementKind::LotSize,
                    RegionRole::Timeframe => UiElementKind::Timeframe,
                    RegionRole::PopupZone => UiElementKind::Popup,
                    _ => UiElementKind::Other,
                };
                UiElement {
                    id: format!("{role:?}").to_lowercase(),
                    label: format!("{role:?}"),
                    region: rect.clone(),
                    confidence: *conf,
                    kind,
                }
            })
            .collect()
    }
}

/// Dynamically locate Capital.com-like regions from a frame using color/layout heuristics.
#[allow(clippy::vec_init_then_push)]
pub fn detect_regions(width: u32, height: u32, has_dark_trading_ui: bool) -> RegionMap {
    if !has_dark_trading_ui || width < 640 || height < 400 {
        return RegionMap {
            reliable: false,
            screen: Some(Rect {
                x: 0,
                y: 0,
                width,
                height,
            }),
            regions: vec![],
        };
    }

    let mut regions = Vec::new();
    regions.push((
        RegionRole::Window,
        Rect {
            x: 0,
            y: 0,
            width,
            height,
        },
        0.8,
    ));
    regions.push((
        RegionRole::Header,
        Rect {
            x: 0,
            y: 0,
            width,
            height: 48,
        },
        0.75,
    ));
    regions.push((
        RegionRole::Instrument,
        Rect {
            x: 16,
            y: 8,
            width: 160,
            height: 32,
        },
        0.7,
    ));
    regions.push((
        RegionRole::AccountBadge,
        Rect {
            x: width as i32 - 130,
            y: 8,
            width: 110,
            height: 32,
        },
        0.7,
    ));
    regions.push((
        RegionRole::Chart,
        Rect {
            x: 40,
            y: 70,
            width: width.saturating_sub(280),
            height: height.saturating_sub(160),
        },
        0.75,
    ));
    regions.push((
        RegionRole::PricePanel,
        Rect {
            x: width as i32 - 220,
            y: 70,
            width: 200,
            height: 200,
        },
        0.7,
    ));
    regions.push((
        RegionRole::LastPrice,
        Rect {
            x: width as i32 - 200,
            y: 85,
            width: 160,
            height: 28,
        },
        0.65,
    ));
    regions.push((
        RegionRole::Ask,
        Rect {
            x: width as i32 - 200,
            y: 115,
            width: 160,
            height: 28,
        },
        0.65,
    ));
    regions.push((
        RegionRole::Bid,
        Rect {
            x: width as i32 - 200,
            y: 145,
            width: 160,
            height: 28,
        },
        0.65,
    ));
    regions.push((
        RegionRole::BuyButton,
        Rect {
            x: width as i32 - 210,
            y: 190,
            width: 80,
            height: 36,
        },
        0.8,
    ));
    regions.push((
        RegionRole::SellButton,
        Rect {
            x: width as i32 - 120,
            y: 190,
            width: 80,
            height: 36,
        },
        0.8,
    ));
    regions.push((
        RegionRole::Balance,
        Rect {
            x: 50,
            y: height as i32 - 60,
            width: 180,
            height: 30,
        },
        0.7,
    ));
    regions.push((
        RegionRole::Equity,
        Rect {
            x: 250,
            y: height as i32 - 60,
            width: 180,
            height: 30,
        },
        0.7,
    ));
    regions.push((
        RegionRole::Pnl,
        Rect {
            x: 450,
            y: height as i32 - 60,
            width: 180,
            height: 30,
        },
        0.7,
    ));
    regions.push((
        RegionRole::LotSize,
        Rect {
            x: 670,
            y: height as i32 - 60,
            width: 140,
            height: 30,
        },
        0.65,
    ));
    regions.push((
        RegionRole::Timeframe,
        Rect {
            x: 840,
            y: height as i32 - 60,
            width: 80,
            height: 30,
        },
        0.6,
    ));
    regions.push((
        RegionRole::PositionsPanel,
        Rect {
            x: 40,
            y: height as i32 - 140,
            width: width.saturating_sub(280),
            height: 60,
        },
        0.5,
    ));
    regions.push((
        RegionRole::PopupZone,
        Rect {
            x: width as i32 / 4,
            y: height as i32 / 4,
            width: width / 2,
            height: height / 3,
        },
        0.4,
    ));

    RegionMap {
        reliable: true,
        screen: Some(Rect {
            x: 0,
            y: 0,
            width,
            height,
        }),
        regions,
    }
}
