use serde::Deserialize;

use super::{GeocodedPlace, GeolocationError, IpLocation, MAX_RESULTS};

#[derive(Deserialize)]
struct FeatureCollection {
    r#type: String,
    features: Vec<Feature>,
}

#[derive(Deserialize)]
struct Feature {
    r#type: String,
    geometry: Geometry,
    properties: Properties,
}

#[derive(Deserialize)]
struct Geometry {
    r#type: String,
    coordinates: Vec<f64>,
}

#[derive(Deserialize)]
struct Properties {
    name: Option<String>,
    housenumber: Option<String>,
    street: Option<String>,
    postcode: Option<String>,
    city: Option<String>,
    district: Option<String>,
    state: Option<String>,
    country: Option<String>,
}

#[derive(Deserialize)]
struct ExitResponse {
    success: bool,
    ip: Option<String>,
    latitude: Option<f64>,
    longitude: Option<f64>,
    city: Option<String>,
    region: Option<String>,
    country: Option<String>,
    country_code: Option<String>,
    timezone: Option<ExitTimezone>,
}

#[derive(Deserialize)]
struct ExitTimezone {
    id: Option<String>,
}

/// Coordinates are text here, and what GeoJS does not know is left out.
#[derive(Deserialize)]
struct GeoJsResponse {
    ip: Option<String>,
    latitude: Option<String>,
    longitude: Option<String>,
    city: Option<String>,
    region: Option<String>,
    country: Option<String>,
    country_code: Option<String>,
    timezone: Option<String>,
}

#[derive(Deserialize)]
struct CensusResponse {
    result: CensusResult,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CensusResult {
    address_matches: Vec<CensusMatch>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CensusMatch {
    matched_address: String,
    coordinates: CensusCoordinates,
}

#[derive(Deserialize)]
struct CensusCoordinates {
    x: f64,
    y: f64,
}

pub(super) fn census(body: &[u8]) -> Result<Vec<GeocodedPlace>, GeolocationError> {
    let response: CensusResponse =
        serde_json::from_slice(body).map_err(|_| GeolocationError::InvalidResponse)?;
    response
        .result
        .address_matches
        .into_iter()
        .take(MAX_RESULTS)
        .map(|matched| {
            if !valid_coordinates(matched.coordinates.y, matched.coordinates.x) {
                return Err(GeolocationError::InvalidResponse);
            }
            let label =
                text(Some(matched.matched_address))?.ok_or(GeolocationError::InvalidResponse)?;
            Ok(GeocodedPlace {
                latitude: matched.coordinates.y,
                longitude: matched.coordinates.x,
                label,
            })
        })
        .collect()
}

pub(super) fn places(body: &[u8]) -> Result<Vec<GeocodedPlace>, GeolocationError> {
    let response: FeatureCollection =
        serde_json::from_slice(body).map_err(|_| GeolocationError::InvalidResponse)?;
    if response.r#type != "FeatureCollection" {
        return Err(GeolocationError::InvalidResponse);
    }
    response
        .features
        .into_iter()
        .take(MAX_RESULTS)
        .map(|feature| {
            let coordinates = feature.geometry.coordinates;
            if feature.r#type != "Feature"
                || feature.geometry.r#type != "Point"
                || coordinates.len() != 2
                || !valid_coordinates(coordinates[1], coordinates[0])
            {
                return Err(GeolocationError::InvalidResponse);
            }
            Ok(GeocodedPlace {
                latitude: coordinates[1],
                longitude: coordinates[0],
                label: label(feature.properties)?,
            })
        })
        .collect()
}

pub(super) fn exit(body: &[u8], source: &str) -> Result<IpLocation, GeolocationError> {
    let response = serde_json::from_slice(body).map_err(|_| GeolocationError::InvalidResponse)?;
    located(response, source)
}

pub(super) fn geojs(body: &[u8], source: &str) -> Result<IpLocation, GeolocationError> {
    let response: GeoJsResponse =
        serde_json::from_slice(body).map_err(|_| GeolocationError::InvalidResponse)?;
    let degrees = |value: Option<String>| -> Option<f64> { value?.parse().ok() };
    let mut location = located(
        ExitResponse {
            // The word it has instead of coordinates for an address it cannot place.
            success: response.latitude.as_deref() != Some("nil"),
            ip: response.ip,
            latitude: degrees(response.latitude),
            longitude: degrees(response.longitude),
            city: response.city,
            region: response.region,
            country: response.country,
            country_code: response.country_code,
            timezone: Some(ExitTimezone {
                id: response.timezone,
            }),
        },
        source,
    )?;
    if location.region.is_none() && location.city.is_none() {
        // It knows only the country then, and the time zone is that of the country's middle.
        location.timezone = None;
    }
    Ok(location)
}

fn located(response: ExitResponse, source: &str) -> Result<IpLocation, GeolocationError> {
    if !response.success {
        return Err(GeolocationError::ServiceRejected);
    }
    let latitude = response.latitude.ok_or(GeolocationError::InvalidResponse)?;
    let longitude = response
        .longitude
        .ok_or(GeolocationError::InvalidResponse)?;
    if !valid_coordinates(latitude, longitude) {
        return Err(GeolocationError::InvalidResponse);
    }
    let ip = response
        .ip
        .ok_or(GeolocationError::InvalidResponse)?
        .parse()
        .map_err(|_| GeolocationError::InvalidResponse)?;
    let country = text(response.country)?.ok_or(GeolocationError::InvalidResponse)?;
    let country_code = text(response.country_code)?
        .map(|code| {
            if code.len() != 2 || !code.bytes().all(|byte| byte.is_ascii_alphabetic()) {
                return Err(GeolocationError::InvalidResponse);
            }
            Ok(code.to_ascii_uppercase())
        })
        .transpose()?;
    // The country still counts when nobody knows the time zone by that name.
    let timezone = response
        .timezone
        .and_then(|timezone| timezone.id)
        .and_then(|name| cm_model::Timezone::parse(&name).ok())
        .map(|zone| zone.as_str().to_owned());
    Ok(IpLocation {
        ip,
        latitude,
        longitude,
        city: text(response.city)?,
        region: text(response.region)?,
        country,
        country_code,
        timezone,
        source: text(Some(source.to_owned()))?.ok_or(GeolocationError::InvalidResponse)?,
    })
}

fn valid_coordinates(latitude: f64, longitude: f64) -> bool {
    latitude.is_finite()
        && longitude.is_finite()
        && (-90.0..=90.0).contains(&latitude)
        && (-180.0..=180.0).contains(&longitude)
}

fn text(value: Option<String>) -> Result<Option<String>, GeolocationError> {
    let Some(value) = value else {
        return Ok(None);
    };
    let value = value.trim();
    if value.chars().count() > 256 || value.chars().any(char::is_control) {
        return Err(GeolocationError::InvalidResponse);
    }
    Ok((!value.is_empty()).then(|| value.to_owned()))
}

fn label(properties: Properties) -> Result<String, GeolocationError> {
    let mut parts = Vec::new();
    let name = text(properties.name)?;
    let house = text(properties.housenumber)?;
    let street = text(properties.street)?;
    if let Some(name) = name {
        parts.push(name);
    }
    let street = match (house, street) {
        (Some(house), Some(street)) => Some(format!("{house} {street}")),
        (house, street) => street.or(house),
    };
    for part in [
        street,
        text(properties.city)?,
        text(properties.district)?,
        text(properties.state)?,
        text(properties.postcode)?,
        text(properties.country)?,
    ]
    .into_iter()
    .flatten()
    {
        if !parts.contains(&part) {
            parts.push(part);
        }
    }
    let label = parts.join(", ");
    if label.is_empty() || label.chars().count() > 512 {
        return Err(GeolocationError::InvalidResponse);
    }
    Ok(label)
}
