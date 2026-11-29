ALTER TABLE instances ADD COLUMN android_phone_number TEXT
  CHECK (android_phone_number IS NULL OR (
    length(android_phone_number) BETWEEN 2 AND 16
    AND substr(android_phone_number, 1, 1) = '+'
    AND substr(android_phone_number, 2, 1) BETWEEN '1' AND '9'
    AND substr(android_phone_number, 2) NOT GLOB '*[^0-9]*'
  ));
