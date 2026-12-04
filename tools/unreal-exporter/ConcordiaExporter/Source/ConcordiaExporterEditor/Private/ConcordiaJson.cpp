// Concordia Exporter: small JSON helpers shared by the dumps. Our own code, MIT OR Apache-2.0.

#include "ConcordiaJson.h"

#include "Serialization/JsonSerializer.h"
#include "Serialization/JsonWriter.h"
#include "UObject/UnrealType.h"

namespace ConcordiaJson
{
	FString AssetRef(const UObject* Object)
	{
		if (Object == nullptr)
		{
			return FString();
		}
		const FString Path = Object->GetPathName();
		const bool bEngine = Path.StartsWith(TEXT("/Engine/")) || Path.StartsWith(TEXT("/Script/"));
		return bEngine ? FString(TEXT("engine_ref:")) + Path : Path;
	}

	TSharedRef<FJsonValue> AssetRefValue(const UObject* Object)
	{
		if (Object == nullptr)
		{
			return MakeShared<FJsonValueNull>();
		}
		return MakeShared<FJsonValueString>(AssetRef(Object));
	}

	TSharedRef<FJsonValue> Vector(const FVector& Value)
	{
		return MakeShared<FJsonValueArray>(TArray<TSharedPtr<FJsonValue>>{
			MakeShared<FJsonValueNumber>(Value.X), MakeShared<FJsonValueNumber>(Value.Y),
			MakeShared<FJsonValueNumber>(Value.Z)});
	}

	TSharedRef<FJsonValue> Quat(const FQuat& Value)
	{
		return MakeShared<FJsonValueArray>(TArray<TSharedPtr<FJsonValue>>{
			MakeShared<FJsonValueNumber>(Value.X), MakeShared<FJsonValueNumber>(Value.Y),
			MakeShared<FJsonValueNumber>(Value.Z), MakeShared<FJsonValueNumber>(Value.W)});
	}

	TSharedRef<FJsonObject> Transform(const FVector& Location, const FQuat& Rotation, const FVector& Scale)
	{
		TSharedRef<FJsonObject> Out = MakeShared<FJsonObject>();
		Out->SetField(TEXT("translation"), Vector(Location));
		Out->SetField(TEXT("rotation"), Quat(Rotation));
		Out->SetField(TEXT("scale"), Vector(Scale));
		return Out;
	}

	FString SnakeCase(const FString& Name, bool bIsBool)
	{
		FString Source = Name;
		if (bIsBool && Source.Len() > 1 && Source[0] == TEXT('b') && FChar::IsUpper(Source[1]))
		{
			Source.RightChopInline(1);
		}
		FString Out;
		for (int32 Index = 0; Index < Source.Len(); ++Index)
		{
			const TCHAR C = Source[Index];
			const bool bBoundary = Index > 0 && FChar::IsUpper(C)
				&& (FChar::IsLower(Source[Index - 1]) || FChar::IsDigit(Source[Index - 1])
					|| (Index + 1 < Source.Len() && FChar::IsLower(Source[Index + 1])));
			if (bBoundary)
			{
				Out.AppendChar(TEXT('_'));
			}
			Out.AppendChar(FChar::ToLower(C));
		}
		return Out;
	}

	static TSharedRef<FJsonValue> PropertyValue(const FProperty* Property, const void* Value, TSet<FString>& OutReferences)
	{
		if (const FBoolProperty* Bool = CastField<FBoolProperty>(Property))
		{
			return MakeShared<FJsonValueBoolean>(Bool->GetPropertyValue(Value));
		}
		if (const FNumericProperty* Numeric = CastField<FNumericProperty>(Property))
		{
			if (!Numeric->IsEnum())
			{
				const double Number = Numeric->IsFloatingPoint()
					? Numeric->GetFloatingPointPropertyValue(Value)
					: static_cast<double>(Numeric->GetSignedIntPropertyValue(Value));
				return MakeShared<FJsonValueNumber>(Number);
			}
		}
		if (const FObjectPropertyBase* ObjectProperty = CastField<FObjectPropertyBase>(Property))
		{
			const UObject* Object = ObjectProperty->GetObjectPropertyValue(Value);
			if (Object != nullptr && Object->IsAsset())
			{
				OutReferences.Add(Object->GetPathName());
			}
			return AssetRefValue(Object);
		}
		FString Text;
		Property->ExportTextItem_Direct(Text, Value, nullptr, nullptr, PPF_None);
		return MakeShared<FJsonValueString>(Text);
	}

	TSharedRef<FJsonObject> Properties(const UObject* Object, const UClass* StopAt, TSet<FString>& OutReferences)
	{
		TSharedRef<FJsonObject> Out = MakeShared<FJsonObject>();
		for (TFieldIterator<FProperty> It(Object->GetClass()); It; ++It)
		{
			const FProperty* Property = *It;
			if (Property->GetOwnerClass() == StopAt || Property->HasAnyPropertyFlags(CPF_Transient | CPF_Deprecated))
			{
				continue;
			}
			const FStructProperty* Struct = CastField<FStructProperty>(Property);
			if (Struct != nullptr && Struct->Struct->GetFName() == TEXT("ExpressionInput"))
			{
				continue; // links are written as `inputs`
			}
			const void* Value = Property->ContainerPtrToValuePtr<void>(Object);
			const FString Key = SnakeCase(Property->GetName(), Property->IsA<FBoolProperty>());
			Out->SetField(Key, PropertyValue(Property, Value, OutReferences));
		}
		return Out;
	}

	FString Write(const TSharedRef<FJsonObject>& Object)
	{
		FString Out;
		const TSharedRef<TJsonWriter<TCHAR, TCondensedJsonPrintPolicy<TCHAR>>> Writer =
			TJsonWriterFactory<TCHAR, TCondensedJsonPrintPolicy<TCHAR>>::Create(&Out);
		FJsonSerializer::Serialize(Object, Writer);
		return Out;
	}

	TArray<TSharedPtr<FJsonValue>> SortedStrings(const TSet<FString>& Values)
	{
		TArray<FString> Sorted = Values.Array();
		Sorted.Sort();
		TArray<TSharedPtr<FJsonValue>> Out;
		for (const FString& Value : Sorted)
		{
			Out.Add(MakeShared<FJsonValueString>(Value));
		}
		return Out;
	}
}
