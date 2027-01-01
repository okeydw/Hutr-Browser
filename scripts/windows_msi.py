import ctypes as ct
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import tempfile
import uuid
import zlib


UPGRADE = uuid.UUID("cb6f16e8-1fd5-49a0-b366-d7ba19300594")
BUNDLE = "Hutr Browser"


def guid(value):
    return "{" + str(value).upper() + "}"


def identifier(value):
    return guid(uuid.uuid5(UPGRADE, value))


def checked(function, *args):
    status = function(*args)
    if status:
        raise OSError(status, f"{function.__name__}: {ct.FormatError(status)}")


def table(msi, db, work, name, columns, keys, rows):
    fields = [field.split(":") for field in columns.split()]
    lines = [[column for column, _ in fields], [kind for _, kind in fields], [name, *keys.split()]]
    for row in rows:
        if len(row) != len(fields):
            raise ValueError(f"Incorrect column count in {name}")
        line = [str(v) for v in row]
        if any(re.search(r"[\r\n\t]", field) for field in line):
            raise ValueError(f"Invalid table entry in {name}")
        lines.append(line)
    path = work / (name + ".idt")
    path.write_text("".join("\t".join(line) + "\n" for line in lines), encoding="ascii", newline="\r\n")
    checked(msi.MsiDatabaseImportW, db, str(work), path.name)


def add_cab(msi, db, cab):
    view = ct.c_uint()
    statement = "INSERT INTO `_Streams` (`Name`, `Data`) VALUES (?, ?)"
    checked(msi.MsiDatabaseOpenViewW, db, statement, ct.byref(view))
    record = msi.MsiCreateRecord(2)
    try:
        checked(msi.MsiRecordSetStringW, record, 1, cab.name)
        checked(msi.MsiRecordSetStreamW, record, 2, str(cab))
        checked(msi.MsiViewExecute, view, record)
        checked(msi.MsiViewClose, view)
    finally:
        msi.MsiCloseHandle(record)
        msi.MsiCloseHandle(view)


def summary(msi, db):
    info = ct.c_uint()
    checked(msi.MsiGetSummaryInformationW, db, None, 12, ct.byref(info))
    try:
        for key, value in [(1,1252), (2,"Installation Database"), (3,BUNDLE), (4,"Hutr"),
                           (7,"x64;1033"), (9,guid(uuid.uuid4())), (14,500), (15,10), (18,"Hutr")]:
            kind = 2 if key == 1 else 3 if isinstance(value, int) else 30
            checked(msi.MsiSummaryInfoSetPropertyW, info, key, kind,
                    value if kind != 30 else 0, None, value if kind == 30 else None)
        checked(msi.MsiSummaryInfoPersist, info)
    finally:
        msi.MsiCloseHandle(info)


def cabinet(work, files):
    cab = work / "Hutr.cab"
    lines = [".OPTION EXPLICIT", ".Set CabinetNameTemplate=Hutr.cab", ".Set DiskDirectoryTemplate=.",
             ".Set MaxDiskSize=0", ".Set MaxCabinetSize=0", ".Set Cabinet=on", ".Set Compress=on",
             ".Set CompressionType=MSZIP", ".Set FolderSizeThreshold=0"]
    for source, key in files:
        dest = work / key
        shutil.copyfile(source, dest)
        lines.append(key)
    (work / "files.ddf").write_text("\n".join(lines)+"\n", encoding="ascii", newline="\r\n")
    tool = Path(os.environ["SystemRoot"]) / "System32/makecab.exe"
    result = subprocess.run([tool, "/F", "files.ddf"], cwd=work, stdout=subprocess.PIPE,
                            stderr=subprocess.STDOUT, timeout=600)
    if result.returncode or not cab.is_file():
        raise RuntimeError(result.stdout[-1500:].decode("oem",errors="replace"))
    return cab


def render_png(size):
    rows = bytearray()
    for y in range(size):
        rows.append(0)
        hr = 222 - (y * 92 // size)
        hg = 169 - (y * 88 // size)
        hb = 255 - (y * 10 // size)
        for x in range(size):
            sr = 0.0
            sg = 0.0
            sb = 0.0
            sa = 0
            for sy in range(4):
                py = (y * 4 + sy + 0.5) * 8.0 / size
                qy = abs(py - 16.0) - 8.5
                oy = qy if qy > 0.0 else 0.0
                for sx in range(4):
                    px = (x * 4 + sx + 0.5) * 8.0 / size
                    qx = abs(px - 16.0) - 8.5
                    ox = qx if qx > 0.0 else 0.0
                    inside_max = qx if qx > qy else qy
                    dist = (ox * ox + oy * oy) ** 0.5 + (inside_max if inside_max < 0.0 else 0.0) - 6.5
                    if dist <= 0.0:
                        v = (py - 16.0) / 0.72 + 16.0
                        u = (px - 16.0) / 0.72 + 13.5 - (16.0 - v) * 0.2
                        if 3.0 <= v < 29.0 and (
                            (1.5 <= u < 8.5)
                            or (18.5 <= u < 25.5)
                            or (8.5 <= u < 18.5 and 13.0 <= v < 19.0)
                        ):
                            sr += hr
                            sg += hg
                            sb += hb
                        elif dist > -1.0:
                            sr += 76.0
                            sg += 59.0
                            sb += 120.0
                        else:
                            t = (py - 1.0) / 30.0
                            if t < 0.0:
                                t = 0.0
                            elif t > 1.0:
                                t = 1.0
                            sr += 15.0 + 11.0 * t
                            sg += 20.0 + 14.0 * t
                            sb += 32.0 + 22.0 * t
                        sa += 1
            if sa > 0:
                r = min(255, max(0, round(sr / sa)))
                g = min(255, max(0, round(sg / sa)))
                b = min(255, max(0, round(sb / sa)))
                a = min(255, (sa * 255 + 8) // 16)
                rows.extend((r, g, b, a))
            else:
                rows.extend((0, 0, 0, 0))

    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

    ihdr = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(bytes(rows), 9)) + chunk(b"IEND", b"")


def write_icon(path):
    sizes = (16, 32, 48, 128, 256)
    images = [render_png(s) for s in sizes]
    header = bytearray(struct.pack("<HHH", 0, 1, len(sizes)))
    offset = 6 + len(sizes) * 16
    for size, img in zip(sizes, images):
        dim = 0 if size >= 256 else size
        header.extend(struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(img), offset))
        offset += len(img)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(bytes(header) + b"".join(images))


def write_package(bundle, work, dest, version):
    msi = ct.WinDLL("msi.dll", winmode=0x800)
    version = version.removeprefix("v")
    if not re.fullmatch(r"[0-9]{1,3}[.][0-9]{1,3}[.][0-9]{1,5}",version):
        raise ValueError("Windows Installer expects a numeric major.minor.build version")
    if any(n > maximum for n,maximum in zip(map(int,version.split(".")),(255,255,65535))):
        raise ValueError("Windows Installer version out of range")
    expected = {"LICENSE","hutr-browser.exe","chromium"}
    if {p.name for p in bundle.iterdir()} != expected:
        raise ValueError("Unexpected contents in Windows stage")
    dirs = [("TARGETDIR","","SourceDir"),("LocalAppDataFolder","TARGETDIR","."),
            ("ProgramMenuFolder","TARGETDIR","."),("DesktopFolder","TARGETDIR","."),
            ("Programs","LocalAppDataFolder","Programs"),
            ("INSTALLDIR","Programs","HutrFull|Hutr Browser Full")]
    ids = {bundle:"INSTALLDIR"}
    components, files, inputs = [],[],[]
    for source in sorted(bundle.rglob("*")):
        name = source.name
        if not re.fullmatch(r"[a-zA-Z0-9 _.+-]+", name) or source.lstat().st_file_attributes & 0x400:
            raise ValueError(f"Unexpected filename or link: {name}")
        parent = ids[source.parent]
        if source.is_dir():
            key = "D" + str(len(ids))
            ids[source] = key
            dirs.append((key,parent,key+"|"+name))
            continue
        index = len(files)+1
        key = f"F{index:04}"
        component = "C"+key
        inputs.append((source,key))
        components.append((component,identifier(source.relative_to(bundle).as_posix()),parent,256,"",key))
        files.append((key,component,key+"|"+name,source.stat().st_size,"","",512,index))
        if source == bundle / "hutr-browser.exe":
            app_key = key
    cab = cabinet(work,inputs)
    icon_name = "HutrIcon.ico"
    write_icon(work / "Icon" / icon_name)
    db = ct.c_uint()
    checked(msi.MsiOpenDatabaseW,str(dest),ct.c_void_p(3),ct.byref(db))
    try:
        def add(name, columns, keys, rows):
            table(msi,db,work,name,columns,keys,rows)
        add("Property","Property:s72 Value:l0","Property",[
            ("ProductName","Hutr Browser Full"),("Manufacturer","Hutr"),("ProductLanguage","1033"),
            ("ProductVersion",version),("ProductCode",guid(uuid.uuid4())),("UpgradeCode",guid(UPGRADE)),
            ("SecureCustomProperties","OLDHUTR;NEWERHUTR;INSTALLDIR;DESKTOP_SHORTCUT"),
            ("ARPNOMODIFY","1"),("REBOOT","ReallySuppress"),
            ("ARPPRODUCTICON",icon_name),
            ("ARPURLINFOABOUT","https://github.com/okeydw/Hutr-Browser")])
        add("Icon","Name:s72 Data:v0","Name",[(icon_name,icon_name)])
        add("Directory","Directory:s72 Directory_Parent:S72 DefaultDir:l255","Directory",dirs)
        add("Feature","Feature:s38 Feature_Parent:S38 Title:L64 Description:L255 Display:I2 Level:i2 Directory_:S72 Attributes:i2",
            "Feature",[("Full","","Hutr Browser Full","","1",1,"INSTALLDIR",0)])
        components.append(("Shortcut",identifier("shortcut"),"INSTALLDIR",260,"","InstallPath"))
        components.append(("DesktopShortcut",identifier("desktop-shortcut"),"INSTALLDIR",260,'DESKTOP_SHORTCUT="1"',"DesktopShortcutKey"))
        add("Component","Component:s72 ComponentId:S38 Directory_:s72 Attributes:i2 Condition:S255 KeyPath:S72",
            "Component",components)
        add("FeatureComponents","Feature_:s38 Component_:s72","Feature_ Component_",[("Full",row[0]) for row in components])
        add("File","File:s72 Component_:s72 FileName:l255 FileSize:i4 Version:S72 Language:S20 Attributes:I2 Sequence:i2",
            "File",files)
        add("Media","DiskId:i2 LastSequence:i2 DiskPrompt:L64 Cabinet:S255 VolumeLabel:S32 Source:S72",
            "DiskId",[(1,len(files),"","#"+cab.name,"","")])
        add("Registry","Registry:s72 Root:i2 Key:l255 Name:L255 Value:L0 Component_:s72",
            "Registry",[
                ("InstallPath",1,r"Software\Hutr\Full","InstallDir","[INSTALLDIR]","Shortcut"),
                ("DesktopShortcutKey",1,r"Software\Hutr\Full","DesktopShortcut","1","DesktopShortcut"),
            ])
        add("Shortcut","Shortcut:s72 Directory_:s72 Name:l128 Component_:s72 Target:s72 Arguments:S255 Description:L255 "
            "Hotkey:I2 Icon_:S72 IconIndex:I2 ShowCmd:I2 WkDir:S72","Shortcut",
            [
                ("Hutr","ProgramMenuFolder","HutrFull|Hutr Browser Full","Shortcut","[#"+app_key+"]","","Hutr Browser Full",
                 "",icon_name,0,1,"INSTALLDIR"),
                ("HutrDesktop","DesktopFolder","HutrDesk|Hutr Browser","DesktopShortcut","[#"+app_key+"]","","Hutr Browser Full",
                 "",icon_name,0,1,"INSTALLDIR"),
            ])
        add("Upgrade","UpgradeCode:s38 VersionMin:S20 VersionMax:S20 Language:S255 Attributes:i4 Remove:S255 ActionProperty:s72",
            "UpgradeCode VersionMin VersionMax Language Attributes",
            [(guid(UPGRADE),"",version,"",512,"","OLDHUTR"),(guid(UPGRADE),version,"","",2,"","NEWERHUTR")])
        add("LaunchCondition","Condition:s255 Description:l255","Condition",
            [("Installed OR NOT NEWERHUTR","A newer Hutr Browser Full version is installed.")])
        sequence = [("CostInitialize",800),("FileCost",900),("CostFinalize",1000),
                    ("InstallValidate",1400),("InstallInitialize",1500),("InstallFiles",4000),("InstallFinalize",6600)]
        columns = "Action:s72 Condition:S255 Sequence:I2"
        add("AdminExecuteSequence",columns,"Action",[(action,"",pos) for action,pos in sequence+[("InstallAdminPackage",3900)]])
        sequence += [("FindRelatedProducts",25),("LaunchConditions",100),("ValidateProductID",700),
                     ("RemoveExistingProducts",1501),("ProcessComponents",1600),("UnpublishFeatures",1800),
                     ("RemoveRegistryValues",2600),("RemoveShortcuts",3200),("RemoveFiles",3500),
                     ("CreateShortcuts",4500),("WriteRegistryValues",5000),("RegisterUser",6000),
                     ("RegisterProduct",6100),("PublishFeatures",6300),("PublishProduct",6400)]
        add("InstallExecuteSequence",columns,"Action",[(action,"",pos) for action,pos in sequence])
        add_cab(msi,db,cab)
        summary(msi,db)
        checked(msi.MsiDatabaseCommit,db)
    finally:
        msi.MsiCloseHandle(db)


def build(stage, output, version):
    output.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="msi-",dir=output) as temp:
        work = Path(temp).resolve()
        package = work / "Hutr.msi"
        write_package((stage/BUNDLE).resolve(), work, package, version)
        with package.open("rb") as binary:
            digest = hashlib.file_digest(binary,"sha256").hexdigest()
        package.replace(output/"Hutr.msi")
        print("MSI SHA-256",digest)



def bootstrap(package, output):
    package=package.resolve(strict=True)
    with package.open("rb") as binary:
        digest=hashlib.file_digest(binary,"sha256").hexdigest()
    root=Path(__file__).resolve().parents[1]
    output.mkdir(parents=True,exist_ok=True)
    env=dict(os.environ,HUTR_PACKAGE_SIZE=str(package.stat().st_size),HUTR_PACKAGE_SHA256=digest)
    build=subprocess.run(["cargo","build","--offline","--locked","--example","hutr-setup","--release",
                          "--message-format=json-render-diagnostics"],cwd=root,env=env,stdout=subprocess.PIPE,check=True)
    stub=next(Path(item["executable"]) for item in map(json.loads,build.stdout.splitlines())
              if item.get("executable") and item["target"]["name"]=="hutr-setup")
    with tempfile.TemporaryDirectory(prefix="setup-",dir=output) as temp:
        setup=Path(temp)/"Hutr-Full-Setup.exe"
        with setup.open("xb") as target, stub.open("rb") as loader, package.open("rb") as binary:
            shutil.copyfileobj(loader,target)
            shutil.copyfileobj(binary,target)
        check=Path(temp)/"check.msi"
        subprocess.run([setup.resolve(),"--extract-msi",check.resolve()],check=True,timeout=90)
        with check.open("rb") as file:
            if hashlib.file_digest(file,"sha256").hexdigest()!=digest:
                raise ValueError("Installer failed payload verification")
        with setup.open("rb") as file:
            sha256=hashlib.file_digest(file,"sha256").hexdigest()
        setup.replace(output/setup.name)
        print(f"{setup.name} SHA-256 {sha256}")
