//! The one form that every error of the API has.
use axum::{
    Json,
    extract::{
        FromRequest, FromRequestParts, Request,
        rejection::{JsonRejection, QueryRejection},
    },
    http::{StatusCode, header, request::Parts},
    response::{IntoResponse, Response},
};
use serde::{Serialize, de::DeserializeOwned};
use std::borrow::Cow;

/// What went wrong, for a program. The status code follows from it.
///
/// - `access_denied` (403): the request was not made to `localhost`, or the
///   right to show stored values has run out.
/// - `invalid_request` (400, 413, 415 or 422): a parameter or the body is
///   missing, malformed or out of range.
/// - `unknown_zone` (404): no such zone, or no figures of this kind for it.
/// - `unknown_level` (404): the zone has no statistics of its own, only its
///   country has.
/// - `not_found` (404): the API has no such address.
/// - `method_not_allowed` (405): the address does not take this method.
/// - `internal` (500): a fault in the server.
/// - `database_unavailable` (503): the database could not be read. It is worth
///   trying again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
#[cfg_attr(test, schema(as = ApiErrorCode))]
pub(crate) enum Code {
    AccessDenied,
    InvalidRequest,
    UnknownZone,
    UnknownLevel,
    NotFound,
    MethodNotAllowed,
    Internal,
    DatabaseUnavailable,
}

/// The body of every answer that is not a success.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
pub(crate) struct ApiError {
    #[serde(skip)]
    status: StatusCode,
    /// What kind of error it is.
    code: Code,
    /// What went wrong in a sentence or two of English that can be shown to
    /// the user. It can change; programs go by `code`.
    message: Cow<'static, str>,
}
impl ApiError {
    const fn new(status: StatusCode, code: Code, message: &'static str) -> Self {
        Self {
            status,
            code,
            message: Cow::Borrowed(message),
        }
    }

    pub const REMOTE: Self = Self::new(
        StatusCode::FORBIDDEN,
        Code::AccessDenied,
        "The server only answers requests made to localhost.",
    );
    pub const CROSS_ORIGIN: Self = Self::new(
        StatusCode::FORBIDDEN,
        Code::AccessDenied,
        "Private data requires a same-origin browser request.",
    );
    pub const NO_RIGHTS: Self = Self::new(
        StatusCode::FORBIDDEN,
        Code::AccessDenied,
        "The right to show stored values has to be reviewed again.",
    );
    pub const ZONE: Self = Self::new(
        StatusCode::NOT_FOUND,
        Code::UnknownZone,
        "There are no such figures for this zone.",
    );
    pub const LEVEL: Self = Self::new(
        StatusCode::NOT_FOUND,
        Code::UnknownLevel,
        "This zone has no statistics of its own, only its country has.",
    );
    pub const NOT_FOUND: Self = Self::new(
        StatusCode::NOT_FOUND,
        Code::NotFound,
        "The server has no such address.",
    );
    pub const METHOD: Self = Self::new(
        StatusCode::METHOD_NOT_ALLOWED,
        Code::MethodNotAllowed,
        "This address does not take that kind of request.",
    );

    pub fn invalid(message: impl Into<Cow<'static, str>>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            code: Code::InvalidRequest,
            message: message.into(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let headers = [(header::CACHE_CONTROL, "no-store")];
        (self.status, headers, Json(self)).into_response()
    }
}
/// The error itself goes to the log only: it can name files and statements.
impl From<sqlx::Error> for ApiError {
    fn from(error: sqlx::Error) -> Self {
        eprintln!("Cannot read from the database: {error}");
        Self::new(
            StatusCode::SERVICE_UNAVAILABLE,
            Code::DatabaseUnavailable,
            "The server could not read its database.",
        )
    }
}
impl From<tokio::task::JoinError> for ApiError {
    fn from(error: tokio::task::JoinError) -> Self {
        eprintln!("A read ended early: {error}");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            Code::Internal,
            "Something went wrong in the server.",
        )
    }
}
// These say what is wrong with the caller's own input, and nothing else.
impl From<QueryRejection> for ApiError {
    fn from(rejection: QueryRejection) -> Self {
        Self {
            status: rejection.status(),
            ..Self::invalid(rejection.body_text())
        }
    }
}
impl From<JsonRejection> for ApiError {
    fn from(rejection: JsonRejection) -> Self {
        Self {
            status: rejection.status(),
            ..Self::invalid(rejection.body_text())
        }
    }
}

/// Axum's `Query`, with errors in the API's form.
pub(crate) struct Query<T>(pub T);
impl<T: DeserializeOwned, S: Send + Sync> FromRequestParts<S> for Query<T> {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, ApiError> {
        let axum::extract::Query(value) =
            axum::extract::Query::from_request_parts(parts, state).await?;
        Ok(Self(value))
    }
}

/// Axum's `Json` for a request's body, with errors in the API's form.
pub(crate) struct Body<T>(pub T);
impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for Body<T> {
    type Rejection = ApiError;
    async fn from_request(request: Request, state: &S) -> Result<Self, ApiError> {
        let Json(value) = Json::from_request(request, state).await?;
        Ok(Self(value))
    }
}

/// The errors that an operation can answer with, for the OpenAPI document.
#[cfg(test)]
#[expect(dead_code, reason = "only their descriptions are used")]
pub(crate) mod responses {
    use super::ApiError;
    use utoipa::IntoResponses;

    #[derive(IntoResponses)]
    #[response(
        status = 403,
        description = "`access_denied`: not a request to `localhost`."
    )]
    pub(crate) struct Denied(ApiError);

    #[derive(IntoResponses)]
    #[response(
        status = 403,
        description = "`access_denied`: not a request to `localhost`, or the right to show stored values has run out."
    )]
    pub(crate) struct NoRights(ApiError);

    #[derive(IntoResponses)]
    #[response(
        status = 400,
        description = "`invalid_request`: a parameter or the body is missing, malformed or out of range."
    )]
    pub(crate) struct Invalid(ApiError);

    #[derive(IntoResponses)]
    pub(crate) enum InvalidBody {
        #[response(
            status = 413,
            description = "`invalid_request`: the body is over 2 MiB."
        )]
        TooLarge(ApiError),
        #[response(
            status = 415,
            description = "`invalid_request`: `Content-Type` is not `application/json`."
        )]
        MediaType(ApiError),
        #[response(
            status = 422,
            description = "`invalid_request`: the body is JSON, but does not have the right fields."
        )]
        Shape(ApiError),
    }

    #[derive(IntoResponses)]
    #[response(
        status = 404,
        description = "`unknown_zone`: no such zone, or no figures of this kind for it."
    )]
    pub(crate) struct UnknownZone(ApiError);

    #[derive(IntoResponses)]
    #[response(
        status = 404,
        description = "`unknown_zone`: no such zone, or no figures of this kind for it. `unknown_level`: the zone has no statistics of its own, only its country has."
    )]
    pub(crate) struct Missing(ApiError);

    #[derive(IntoResponses)]
    #[response(status = 500, description = "`internal`: a fault in the server.")]
    pub(crate) struct Internal(ApiError);

    #[derive(IntoResponses)]
    #[response(
        status = 503,
        description = "`database_unavailable`: the database could not be read. It is worth trying again."
    )]
    pub(crate) struct Database(ApiError);
}
