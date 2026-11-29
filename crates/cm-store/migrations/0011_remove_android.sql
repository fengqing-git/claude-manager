-- The Android emulator was retired; none of its settings are kept.
ALTER TABLE instances DROP COLUMN android_enabled;
ALTER TABLE instances DROP COLUMN android_phone_number;
ALTER TABLE instances DROP COLUMN android_location;
ALTER TABLE instances DROP COLUMN android_model;
ALTER TABLE instances DROP COLUMN android_device_name;
DROP TABLE license_acceptances;
