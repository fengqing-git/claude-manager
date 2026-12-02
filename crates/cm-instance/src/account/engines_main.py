

def main():
    import pwd
    import sys

    found = sign_ins(pwd.getpwuid(os.getuid()).pw_dir, os.environ)
    sys.stdout.write(json.dumps(found) + "\n")


if __name__ == "__main__":
    main()
