// Runs only on the update worker. The caller has verified the manifest signature,
// size and SHA-256 before handing us a DMG and the expected version.
static bool update_tool(NSString *path, NSArray<NSString *> *args) {
    NSTask *task = [NSTask new];
    task.executableURL = [NSURL fileURLWithPath:path];
    task.arguments = args;
    task.standardInput = NSFileHandle.fileHandleWithNullDevice;
    if (![task launchAndReturnError:NULL]) return false;
    [task waitUntilExit];
    return task.terminationStatus == 0;
}

static bool update_identity(NSURL *url, NSString *version) {
    SecCodeRef running = NULL;
    SecRequirementRef requirement = NULL;
    SecStaticCodeRef candidate = NULL;
    bool valid = SecCodeCopySelf(kSecCSDefaultFlags, &running) == errSecSuccess &&
        SecCodeCopyDesignatedRequirement(running, kSecCSDefaultFlags, &requirement) == errSecSuccess &&
        SecStaticCodeCreateWithPath((__bridge CFURLRef)url, kSecCSDefaultFlags, &candidate) == errSecSuccess &&
        SecStaticCodeCheckValidity(candidate, kSecCSStrictValidate | kSecCSCheckNestedCode, requirement) == errSecSuccess;
    if (candidate) CFRelease(candidate);
    if (requirement) CFRelease(requirement);
    if (running) CFRelease(running);
    if (!valid) return false;
    NSDictionary *info = [NSDictionary dictionaryWithContentsOfURL:[url URLByAppendingPathComponent:@"Contents/Info.plist"]];
    return [info[@"CFBundleVersion"] isEqual:version] && [info[@"CFBundleShortVersionString"] isEqual:version] &&
        [info[@"CFBundleIdentifier"] isEqual:NSBundle.mainBundle.bundleIdentifier] &&
        [info[@"CFBundleExecutable"] isEqual:@"Grif"];
}

static int install_image(NSString *image, NSString *version, NSURL *scratch, NSURL *current) {
    NSFileManager *files = NSFileManager.defaultManager;
    NSURL *mount = [scratch URLByAppendingPathComponent:@"volume"];
    NSURL *next = [scratch URLByAppendingPathComponent:@"Grif.app"];
    if (!update_tool(@"/usr/bin/hdiutil", @[@"attach", @"-readonly", @"-nobrowse", @"-noautoopen",
            @"-quiet", @"-mountpoint", mount.path, image])) return EIO;
    NSURL *source = [mount URLByAppendingPathComponent:@"Grif.app"];
    struct stat st;
    bool copied = lstat(source.fileSystemRepresentation, &st) == 0 && S_ISDIR(st.st_mode) &&
        [files copyItemAtURL:source toURL:next error:NULL];
    if (!update_tool(@"/usr/bin/hdiutil", @[@"detach", @"-quiet", mount.path])) return EBUSY;
    if (!copied) return EIO;
    if (!update_identity(next, version)) return EAUTH;

    // Both directories are on the same volume. A failed exchange leaves the
    // installed app intact. Keep the old bundle until Launch Services succeeds.
    if (renamex_np(next.fileSystemRepresentation, current.fileSystemRepresentation, RENAME_SWAP) != 0) return errno;
    NSMutableArray *args = [NSMutableArray arrayWithObjects:@"-n", current.path, @"--env",
        [NSString stringWithFormat:@"GRIF_UPDATE_PARENT=%d", getpid()], nil];
    NSString *config = NSProcessInfo.processInfo.environment[@"GRIF_CONFIG"];
    if (config.length) [args addObjectsFromArray:@[@"--env", [@"GRIF_CONFIG=" stringByAppendingString:config]]];
    [args addObjectsFromArray:@[@"--args", @"--about"]];
    if (update_tool(@"/usr/bin/open", args)) return 0;
    if (renamex_np(next.fileSystemRepresentation, current.fileSystemRepresentation, RENAME_SWAP) != 0) return EBUSY;
    return ENOEXEC;
}

uint32_t grif_run(const uint8_t *path, size_t path_len, const uint8_t *arguments, size_t arguments_len) {
    @autoreleasepool {
        NSURL *current = NSBundle.mainBundle.bundleURL;
        NSString *image = string_of(path, path_len);
        NSString *version = string_of(arguments, arguments_len);
        if (![image.pathExtension isEqual:@"dmg"] || !version.length || ![current.pathExtension isEqual:@"app"]) return EINVAL;
        NSFileManager *files = NSFileManager.defaultManager;
        if (![files isWritableFileAtPath:current.URLByDeletingLastPathComponent.path]) return EACCES;
        NSURL *scratch = [files URLForDirectory:NSItemReplacementDirectory inDomain:NSUserDomainMask
                              appropriateForURL:current create:YES error:NULL];
        if (!scratch) return EIO;
        int result = install_image(image, version, scratch, current);
        // Never recurse into a still mounted image or delete a recovery copy.
        if (result != EBUSY) [files removeItemAtURL:scratch error:NULL];
        return (uint32_t)result;
    }
}
