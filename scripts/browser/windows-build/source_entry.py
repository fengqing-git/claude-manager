"""Use strict cached metadata accounting around the unmodified preparation tool."""

from windows_space import install

install()

from prepare import main


if __name__ == "__main__":
    raise SystemExit(main())
