#pragma once

#include <windows.h>

#include <stdexcept>
#include <string>
#include <utility>

namespace gate {

struct Error : std::exception {
  const char* operation;
  DWORD code;
  Error(const char* label, DWORD error) : operation(label), code(error) {}
  const char* what() const noexcept override { return operation; }
};

inline void Require(bool value, const char* label) {
  if (!value) throw Error(label, ERROR_INVALID_DATA);
}

inline void Check(BOOL value, const char* label) {
  if (!value) throw Error(label, GetLastError());
}

class Handle {
 public:
  explicit Handle(HANDLE value = nullptr) : value_(value) {}
  Handle(const Handle&) = delete;
  Handle& operator=(const Handle&) = delete;
  Handle(Handle&& other) noexcept : value_(other.release()) {}
  Handle& operator=(Handle&& other) noexcept {
    if (this != &other) {
      reset();
      value_ = other.release();
    }
    return *this;
  }
  ~Handle() { reset(); }
  HANDLE get() const { return value_; }
  HANDLE release() { return std::exchange(value_, nullptr); }
  void reset(HANDLE value = nullptr) {
    if (value_ && value_ != INVALID_HANDLE_VALUE) CloseHandle(value_);
    value_ = value;
  }

 private:
  HANDLE value_;
};

std::wstring CurrentSid();

}  // namespace gate
