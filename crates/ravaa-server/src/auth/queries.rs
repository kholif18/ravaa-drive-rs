//! Query strings with backend-specific placeholders

#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
pub const SELECT_USER_BY_EMAIL: &str = "SELECT id, email, password, fullName, avatarPath, role, isActive FROM \"User\" WHERE email = ?";

#[cfg(feature = "postgres")]
pub const SELECT_USER_BY_EMAIL: &str = "SELECT \"id\", \"email\", \"password\", \"fullName\", \"avatarPath\", \"role\", \"isActive\" FROM \"User\" WHERE \"email\" = $1";

#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
pub const SELECT_USER_BY_ID: &str = "SELECT id, email, fullName, avatarPath, role, storageLimit, storageUsed FROM \"User\" WHERE id = ? AND isActive = true";

#[cfg(feature = "postgres")]
pub const SELECT_USER_BY_ID: &str = "SELECT \"id\", \"email\", \"fullName\", \"avatarPath\", \"role\", \"storageLimit\", \"storageUsed\" FROM \"User\" WHERE \"id\" = $1 AND \"isActive\" = true";

#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
pub const SELECT_API_TOKEN_BY_HASH: &str = "SELECT t.\"userId\" AS \"tUserId\", t.\"expiresAt\", t.\"revokedAt\", u.\"id\", u.\"email\", u.\"fullName\", u.\"avatarPath\", u.\"role\", u.\"storageLimit\", u.\"storageUsed\" FROM \"ApiToken\" t JOIN \"User\" u ON u.\"id\" = t.\"userId\" WHERE t.\"tokenHash\" = ? AND u.\"isActive\" = true";

#[cfg(feature = "postgres")]
pub const SELECT_API_TOKEN_BY_HASH: &str = "SELECT t.\"userId\" AS \"tUserId\", t.\"expiresAt\", t.\"revokedAt\", u.\"id\", u.\"email\", u.\"fullName\", u.\"avatarPath\", u.\"role\", u.\"storageLimit\", u.\"storageUsed\" FROM \"ApiToken\" t JOIN \"User\" u ON u.\"id\" = t.\"userId\" WHERE t.\"tokenHash\" = $1 AND u.\"isActive\" = true";

#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
pub const UPDATE_API_TOKEN_LAST_USED_BY_HASH: &str =
    "UPDATE \"ApiToken\" SET \"lastUsedAt\" = ? WHERE \"tokenHash\" = ?";

#[cfg(feature = "postgres")]
pub const UPDATE_API_TOKEN_LAST_USED_BY_HASH: &str =
    "UPDATE \"ApiToken\" SET \"lastUsedAt\" = $1::timestamptz WHERE \"tokenHash\" = $2";

#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
pub const SELECT_API_TOKEN_BY_ID: &str = "SELECT t.\"id\" AS \"tokenId\", t.\"scopes\", t.\"prefix\", t.\"expiresAt\", t.\"revokedAt\", u.\"id\", u.\"email\", u.\"fullName\", u.\"role\" FROM \"ApiToken\" t JOIN \"User\" u ON u.\"id\" = t.\"userId\" WHERE t.\"tokenHash\" = ?";

#[cfg(feature = "postgres")]
pub const SELECT_API_TOKEN_BY_ID: &str = "SELECT t.\"id\" AS \"tokenId\", t.\"scopes\", t.\"prefix\", t.\"expiresAt\", t.\"revokedAt\", u.\"id\", u.\"email\", u.\"fullName\", u.\"role\" FROM \"ApiToken\" t JOIN \"User\" u ON u.\"id\" = t.\"userId\" WHERE t.\"tokenHash\" = $1";

#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
pub const UPDATE_API_TOKEN_LAST_USED_BY_ID: &str =
    "UPDATE \"ApiToken\" SET \"lastUsedAt\" = ? WHERE \"id\" = ?";

#[cfg(feature = "postgres")]
pub const UPDATE_API_TOKEN_LAST_USED_BY_ID: &str =
    "UPDATE \"ApiToken\" SET \"lastUsedAt\" = $1::timestamptz WHERE \"id\" = $2";

#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
pub const UPDATE_USER_PASSWORD: &str = "UPDATE \"User\" SET \"password\" = ? WHERE \"id\" = ?";

#[cfg(feature = "postgres")]
pub const UPDATE_USER_PASSWORD: &str = "UPDATE \"User\" SET \"password\" = $1 WHERE \"id\" = $2";

#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
pub const UPDATE_USER_FULLNAME: &str = "UPDATE \"User\" SET \"fullName\" = ? WHERE \"id\" = ?";

#[cfg(feature = "postgres")]
pub const UPDATE_USER_FULLNAME: &str = "UPDATE \"User\" SET \"fullName\" = $1 WHERE \"id\" = $2";

#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
pub const UPDATE_USER_AVATAR: &str = "UPDATE \"User\" SET \"avatarPath\" = ? WHERE \"id\" = ?";

#[cfg(feature = "postgres")]
pub const UPDATE_USER_AVATAR: &str = "UPDATE \"User\" SET \"avatarPath\" = $1 WHERE \"id\" = $2";

#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
pub const SELECT_USER_PROFILE: &str = "SELECT \"id\", \"email\", \"fullName\", \"avatarPath\", \"role\", \"storageLimit\", \"storageUsed\", \"isActive\", \"createdAt\" FROM \"User\" WHERE \"id\" = ?";

#[cfg(feature = "postgres")]
pub const SELECT_USER_PROFILE: &str = "SELECT \"id\", \"email\", \"fullName\", \"avatarPath\", \"role\", \"storageLimit\", \"storageUsed\", \"isActive\", \"createdAt\" FROM \"User\" WHERE \"id\" = $1";

#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
pub const SELECT_USER_BY_EMAIL_FULL: &str = "SELECT \"id\", \"email\", \"password\", \"fullName\", \"role\", \"isActive\" FROM \"User\" WHERE \"email\" = ?";

#[cfg(feature = "postgres")]
pub const SELECT_USER_BY_EMAIL_FULL: &str = "SELECT \"id\", \"email\", \"password\", \"fullName\", \"role\", \"isActive\" FROM \"User\" WHERE \"email\" = $1";

#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
pub const INSERT_API_TOKEN: &str = "INSERT INTO \"ApiToken\" (\"id\", \"userId\", \"name\", \"tokenHash\", \"prefix\", \"scopes\", \"createdAt\") VALUES (?, ?, ?, ?, ?, ?, ?)";

#[cfg(feature = "postgres")]
pub const INSERT_API_TOKEN: &str = "INSERT INTO \"ApiToken\" (\"id\", \"userId\", \"name\", \"tokenHash\", \"prefix\", \"scopes\", \"createdAt\") VALUES ($1, $2, $3, $4, $5, $6, $7::timestamptz)";

#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
pub const SELECT_USER_PATCH: &str = "SELECT \"id\", \"email\", \"fullName\", \"avatarPath\", \"role\", \"storageLimit\", \"storageUsed\" FROM \"User\" WHERE \"id\" = ?";

#[cfg(feature = "postgres")]
pub const SELECT_USER_PATCH: &str = "SELECT \"id\", \"email\", \"fullName\", \"avatarPath\", \"role\", \"storageLimit\", \"storageUsed\" FROM \"User\" WHERE \"id\" = $1";

#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
pub const SELECT_USER_PASSWORD: &str = "SELECT \"password\" FROM \"User\" WHERE \"id\" = ?";

#[cfg(feature = "postgres")]
pub const SELECT_USER_PASSWORD: &str = "SELECT \"password\" FROM \"User\" WHERE \"id\" = $1";

#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
pub const SELECT_USER_AVATAR: &str = "SELECT \"avatarPath\" FROM \"User\" WHERE \"id\" = ?";

#[cfg(feature = "postgres")]
pub const SELECT_USER_AVATAR: &str = "SELECT \"avatarPath\" FROM \"User\" WHERE \"id\" = $1";

#[cfg(all(feature = "sqlite", not(feature = "postgres")))]
pub const UPDATE_USER_AVATAR_NULL: &str =
    "UPDATE \"User\" SET \"avatarPath\" = NULL WHERE \"id\" = ?";

#[cfg(feature = "postgres")]
pub const UPDATE_USER_AVATAR_NULL: &str =
    "UPDATE \"User\" SET \"avatarPath\" = NULL WHERE \"id\" = $1";
