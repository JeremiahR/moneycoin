//! PNG chart export via plotters (no browser required).

use crate::analytics::fund::BacktestPoint;
use crate::analytics::regime::RegimeSnapshot;
use crate::analytics::{DcaPoint, DrawdownPoint, MoneyScore, VolPoint};
use anyhow::{Context, Result};
use chrono::{TimeZone, Utc};
use plotters::prelude::*;
use std::path::{Path, PathBuf};

const W: u32 = 1280;
const H: u32 = 720;

fn ensure_parent(path: &Path) -> Result<()> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    Ok(())
}

fn ts_to_naive(ts: i64) -> chrono::NaiveDateTime {
    Utc.timestamp_opt(ts, 0)
        .single()
        .map(|t| t.naive_utc())
        .unwrap_or_else(|| Utc.timestamp_opt(0, 0).unwrap().naive_utc())
}

pub fn chart_dca(symbol: &str, series: &[DcaPoint], out: impl AsRef<Path>) -> Result<PathBuf> {
    let out = out.as_ref().to_path_buf();
    ensure_parent(&out)?;
    let out_path = out.clone();
    if series.is_empty() {
        anyhow::bail!("no DCA data for {symbol}");
    }

    let root = BitMapBackend::new(&out_path, (W, H)).into_drawing_area();
    root.fill(&WHITE)?;

    let min_ts = series.first().unwrap().ts;
    let max_ts = series.last().unwrap().ts;
    let max_y = series
        .iter()
        .map(|p| p.value.max(p.cost))
        .fold(0.0_f64, f64::max)
        * 1.05;

    let mut chart = ChartBuilder::on(&root)
        .caption(
            format!("{symbol} DCA — $1/day cumulative value vs cost"),
            ("sans-serif", 28),
        )
        .margin(20)
        .x_label_area_size(45)
        .y_label_area_size(70)
        .build_cartesian_2d(min_ts..max_ts, 0.0..max_y)?;

    chart
        .configure_mesh()
        .x_labels(8)
        .x_label_formatter(&|t| ts_to_naive(*t).format("%Y-%m").to_string())
        .y_desc("USD")
        .draw()?;

    chart
        .draw_series(LineSeries::new(
            series.iter().map(|p| (p.ts, p.cost)),
            RED.stroke_width(2),
        ))?
        .label("Cost basis")
        .legend(|(x, y)| PathElement::new(vec![(x, y), (x + 20, y)], RED));

    chart
        .draw_series(LineSeries::new(
            series.iter().map(|p| (p.ts, p.value)),
            BLUE.stroke_width(2),
        ))?
        .label("Portfolio value")
        .legend(|(x, y)| PathElement::new(vec![(x, y), (x + 20, y)], BLUE));

    chart.configure_series_labels().border_style(BLACK).draw()?;
    root.present().context("write PNG")?;
    drop(root);
    Ok(out)
}

pub fn chart_volatility(
    symbol: &str,
    series: &[VolPoint],
    out: impl AsRef<Path>,
) -> Result<PathBuf> {
    let out = out.as_ref().to_path_buf();
    ensure_parent(&out)?;
    let out_path = out.clone();
    if series.is_empty() {
        anyhow::bail!("no volatility data for {symbol}");
    }

    let root = BitMapBackend::new(&out_path, (W, H)).into_drawing_area();
    root.fill(&WHITE)?;

    let min_ts = series.first().unwrap().ts;
    let max_ts = series.last().unwrap().ts;
    let max_y = series
        .iter()
        .map(|p| p.ann_vol)
        .fold(0.0_f64, f64::max)
        .max(0.1)
        * 1.1;

    let mut chart = ChartBuilder::on(&root)
        .caption(
            format!("{symbol} rolling 30d annualized volatility"),
            ("sans-serif", 28),
        )
        .margin(20)
        .x_label_area_size(45)
        .y_label_area_size(70)
        .build_cartesian_2d(min_ts..max_ts, 0.0..max_y)?;

    chart
        .configure_mesh()
        .x_labels(8)
        .x_label_formatter(&|t| ts_to_naive(*t).format("%Y-%m").to_string())
        .y_desc("Ann. vol")
        .draw()?;

    chart.draw_series(LineSeries::new(
        series.iter().map(|p| (p.ts, p.ann_vol)),
        RGBColor(180, 90, 20).stroke_width(2),
    ))?;

    root.present()?;
    drop(root);
    Ok(out)
}

pub fn chart_drawdown(
    symbol: &str,
    series: &[DrawdownPoint],
    out: impl AsRef<Path>,
) -> Result<PathBuf> {
    let out = out.as_ref().to_path_buf();
    ensure_parent(&out)?;
    let out_path = out.clone();
    if series.is_empty() {
        anyhow::bail!("no drawdown data for {symbol}");
    }

    let root = BitMapBackend::new(&out_path, (W, H)).into_drawing_area();
    root.fill(&WHITE)?;

    let min_ts = series.first().unwrap().ts;
    let max_ts = series.last().unwrap().ts;
    let min_y = series
        .iter()
        .map(|p| p.drawdown.min(p.max_dd_to_date))
        .fold(0.0_f64, f64::min)
        * 1.05;

    let mut chart = ChartBuilder::on(&root)
        .caption(
            format!("{symbol} drawdown & max drawdown to date"),
            ("sans-serif", 28),
        )
        .margin(20)
        .x_label_area_size(45)
        .y_label_area_size(70)
        .build_cartesian_2d(min_ts..max_ts, min_y..0.05)?;

    chart
        .configure_mesh()
        .x_labels(8)
        .x_label_formatter(&|t| ts_to_naive(*t).format("%Y-%m").to_string())
        .y_desc("Drawdown")
        .draw()?;

    chart
        .draw_series(AreaSeries::new(
            series.iter().map(|p| (p.ts, p.drawdown)),
            0.0,
            RGBColor(200, 60, 60).mix(0.35),
        ))?
        .label("Underwater")
        .legend(|(x, y)| Rectangle::new([(x, y - 5), (x + 20, y + 5)], RGBColor(200, 60, 60)));

    chart
        .draw_series(LineSeries::new(
            series.iter().map(|p| (p.ts, p.max_dd_to_date)),
            BLACK.stroke_width(2),
        ))?
        .label("Max DD to date")
        .legend(|(x, y)| PathElement::new(vec![(x, y), (x + 20, y)], BLACK));

    chart.configure_series_labels().border_style(BLACK).draw()?;
    root.present()?;
    drop(root);
    Ok(out)
}

pub fn chart_money_rank(scores: &[MoneyScore], out: impl AsRef<Path>) -> Result<PathBuf> {
    let out = out.as_ref().to_path_buf();
    ensure_parent(&out)?;
    let out_path = out.clone();
    let top: Vec<&MoneyScore> = scores.iter().take(25).collect();
    if top.is_empty() {
        anyhow::bail!("no scores to chart");
    }

    let root = BitMapBackend::new(&out_path, (W, H + 120)).into_drawing_area();
    root.fill(&WHITE)?;

    let n = top.len();
    let max_score = top
        .iter()
        .map(|s| s.score)
        .fold(0.0_f64, f64::max)
        .max(0.01);

    let mut chart = ChartBuilder::on(&root)
        .caption(
            "CAGR / drawdown ranking (Calmar-first)",
            ("sans-serif", 28),
        )
        .margin(20)
        .x_label_area_size(80)
        .y_label_area_size(70)
        .build_cartesian_2d(0usize..n, 0.0..max_score * 1.1)?;

    chart
        .configure_mesh()
        .x_labels(n)
        .x_label_formatter(&|i| {
            top.get(*i)
                .map(|s| s.coin.symbol.clone())
                .unwrap_or_default()
        })
        .y_desc("Score")
        .draw()?;

    chart.draw_series(top.iter().enumerate().map(|(i, s)| {
        let color = match s.coin.category.as_str() {
            "money" | "privacy" => RGBColor(30, 100, 180),
            "stable" => RGBColor(40, 140, 80),
            "commodity" => RGBColor(180, 140, 20),
            _ => RGBColor(120, 120, 120),
        };
        Rectangle::new([(i, 0.0), (i, s.score)], color.filled())
    }))?;

    root.present()?;
    drop(root);
    Ok(out)
}

pub fn chart_fund_equity(series: &[BacktestPoint], out: impl AsRef<Path>) -> Result<PathBuf> {
    let out = out.as_ref().to_path_buf();
    ensure_parent(&out)?;
    let out_path = out.clone();
    if series.is_empty() {
        anyhow::bail!("no fund equity series");
    }

    let root = BitMapBackend::new(&out_path, (W, H)).into_drawing_area();
    root.fill(&WHITE)?;

    let min_ts = series.first().unwrap().ts;
    let max_ts = series.last().unwrap().ts;
    let max_y = series
        .iter()
        .map(|p| p.equity)
        .fold(1.0_f64, f64::max)
        * 1.05;
    let min_y = series
        .iter()
        .map(|p| p.equity)
        .fold(1.0_f64, f64::min)
        * 0.95;

    let mut chart = ChartBuilder::on(&root)
        .caption("Fund equal-weight equity (eligible high-Calmar book)", ("sans-serif", 26))
        .margin(20)
        .x_label_area_size(45)
        .y_label_area_size(70)
        .build_cartesian_2d(min_ts..max_ts, min_y..max_y)?;

    chart
        .configure_mesh()
        .x_labels(8)
        .x_label_formatter(&|t| ts_to_naive(*t).format("%Y-%m").to_string())
        .y_desc("Equity (start=1)")
        .draw()?;

    chart.draw_series(LineSeries::new(
        series.iter().map(|p| (p.ts, p.equity)),
        RGBColor(20, 90, 160).stroke_width(2),
    ))?;

    root.present()?;
    drop(root);
    Ok(out)
}

pub fn chart_regime(symbol: &str, series: &[RegimeSnapshot], out: impl AsRef<Path>) -> Result<PathBuf> {
    let out = out.as_ref().to_path_buf();
    ensure_parent(&out)?;
    let out_path = out.clone();
    if series.is_empty() {
        anyhow::bail!("no regime series for {symbol}");
    }

    let root = BitMapBackend::new(&out_path, (W, H)).into_drawing_area();
    root.fill(&WHITE)?;

    let min_ts = series.first().unwrap().ts;
    let max_ts = series.last().unwrap().ts;

    let mut chart = ChartBuilder::on(&root)
        .caption(
            format!("{symbol} regime score (−1 sell … +1 buy)"),
            ("sans-serif", 28),
        )
        .margin(20)
        .x_label_area_size(45)
        .y_label_area_size(70)
        .build_cartesian_2d(min_ts..max_ts, -1.05_f64..1.05)?;

    chart
        .configure_mesh()
        .x_labels(8)
        .x_label_formatter(&|t| ts_to_naive(*t).format("%Y-%m").to_string())
        .y_desc("Score")
        .draw()?;

    chart.draw_series(LineSeries::new(
        series.iter().map(|p| (p.ts, 0.0)),
        RGBColor(160, 160, 160),
    ))?;

    chart.draw_series(LineSeries::new(
        series.iter().map(|p| (p.ts, p.score)),
        RGBColor(20, 120, 70).stroke_width(2),
    ))?;

    root.present()?;
    drop(root);
    Ok(out)
}

pub fn default_chart_path(kind: &str, symbol: &str) -> PathBuf {
    PathBuf::from(format!("charts/{}_{}.png", symbol.to_uppercase(), kind))
}
